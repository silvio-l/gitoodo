import {
  createContext,
  use,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import {
  feedbackDiagnostics,
  feedbackPendingAttachments,
  feedbackStatus,
  feedbackSubmit,
  openUrl,
  subscribe,
} from "../../core/api";
import { feedbackRelayUrl, feedbackSender } from "../../core/buildConfig";
import { copyText } from "../../core/share";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { privacyUrl } from "../settings/about";
import {
  buildSubmission,
  canSend,
  canSendMessage,
  CATEGORIES,
  detailsText,
  feedbackBody,
  fitsRelay,
  IDLE,
  INVALID_REPLY,
  logText,
  newMessageId,
  NO_ATTACHMENTS,
  NO_REPLY,
  parseDiagnostics,
  parseDraft,
  parseOutboxEvent,
  parsePendingScreenshots,
  parseStatus,
  parseSubmit,
  replyAddress,
  serializeDraft,
  type Attachments,
  type Diagnostics,
  type FeedbackCategory,
  type FeedbackDraft,
  type FeedbackMessage,
  type ReplyContact,
  type Screenshot,
  type SendState,
  withoutPending,
} from "./model";
import { Button } from "../../ui/Button";
import { Screenshots } from "./Screenshots";
import "./FeedbackDialog.css";

const STORAGE_KEY = "gitoodo.feedbackDraft";

const CATEGORY_LABELS = {
  problem: "feedback.categoryProblem",
  idea: "feedback.categoryIdea",
  other: "feedback.categoryOther",
} as const satisfies Readonly<Record<FeedbackCategory, MessageKey>>;

/** The guiding question follows the category; "other" and none ask openly. */
const PROMPTS = {
  problem: "feedback.promptProblem",
  idea: "feedback.promptIdea",
  other: "feedback.prompt",
} as const satisfies Readonly<Record<FeedbackCategory, MessageKey>>;

function loadDraft(): FeedbackDraft {
  try {
    return parseDraft(window.localStorage.getItem(STORAGE_KEY));
  } catch {
    return parseDraft(null);
  }
}

function saveDraft(draft: FeedbackDraft): void {
  try {
    const raw = serializeDraft(draft);
    if (raw === null) window.localStorage.removeItem(STORAGE_KEY);
    else window.localStorage.setItem(STORAGE_KEY, raw);
  } catch {
    // Storage full or blocked: the draft then lives as long as the window.
  }
}

interface Feedback {
  /** Whether this build has a feedback relay; without one the entries are hidden. */
  readonly available: boolean;
  /** Opens the dialog; focus returns to the element focused now when it closes. */
  readonly open: () => void;
}

const FeedbackContext = createContext<Feedback | null>(null);

export function useFeedback(): Feedback {
  const feedback = use(FeedbackContext);
  if (feedback === null) throw new Error("useFeedback outside FeedbackProvider");
  return feedback;
}

/** Keeps the draft across closing and errors and renders the dialog once for the whole app. */
export function FeedbackProvider({ children }: { readonly children: ReactNode }) {
  const [shown, setShown] = useState(false);
  // Screenshots of the draft (#207): kept while the app runs, so closing the dialog keeps them
  // like the text; too large for the stored draft, and never written anywhere but the outbox.
  const [shots, setShots] = useState<readonly Screenshot[]>([]);
  const open = useCallback(() => {
    setShown(true);
  }, []);
  const close = useCallback(() => {
    setShown(false);
  }, []);
  const value = useMemo<Feedback>(() => ({ available: feedbackRelayUrl !== "", open }), [open]);
  return (
    <FeedbackContext value={value}>
      {children}
      {shown && <FeedbackDialog onClose={close} shots={shots} setShots={setShots} />}
    </FeedbackContext>
  );
}

/**
 * Feedback (#205, #206): private, text first, sent through the relay. A sheet in a wide window; in
 * the narrow tray popover it fills the window as its own view. Esc, the close button and every
 * error keep the draft; it is cleared only when the relay accepted the message.
 */
function FeedbackDialog({
  onClose,
  shots,
  setShots,
}: {
  readonly onClose: () => void;
  readonly shots: readonly Screenshot[];
  readonly setShots: (shots: readonly Screenshot[]) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const [draft, setDraft] = useState<FeedbackDraft>(loadDraft);
  const [state, setState] = useState<SendState>(IDLE);
  const [copied, setCopied] = useState(false);
  const pendingId = draft.pendingId;
  // Per message and never preselected: nothing chosen here is carried over to a new message. A
  // message still waiting in the outbox reopens with its own choices, so the form shows what it
  // carries.
  const [attach, setAttach] = useState<Attachments>(
    () => draft.pendingChoices?.attach ?? NO_ATTACHMENTS,
  );
  const [reply, setReply] = useState<ReplyContact>(() => draft.pendingChoices?.reply ?? NO_REPLY);
  const [replyTouched, setReplyTouched] = useState(false);
  const [diagnostics, setDiagnostics] = useState<Diagnostics | null>(null);
  const ids = useId();

  useEffect(() => {
    let active = true;
    feedbackDiagnostics().then(
      (raw) => {
        if (active) setDiagnostics(parseDiagnostics(raw));
      },
      () => {
        // Without the core's answer the details block stays hidden; text alone still works.
      },
    );
    return () => {
      active = false;
    };
  }, []);

  // A message queued before (the dialog was closed, the app restarted) may have been delivered.
  // Asked once, for the id the draft brought along: a send started here gets its answer from
  // the submit call, and asking while that is still on its way finds nothing in the outbox yet,
  // which used to drop the id, so the delivery was never shown (#206).
  const restoredId = useRef(pendingId);
  useEffect(() => {
    const id = restoredId.current;
    if (id === null) return;
    let active = true;
    feedbackStatus(id).then(
      (raw) => {
        const known = parseStatus(raw);
        if (!active) return;
        if (known === null)
          setDraft((current) => (current.pendingId === id ? withoutPending(current) : current));
        else apply(known);
      },
      () => {
        // Unknown for now: the outbox event or the next opening tells.
      },
    );
    return () => {
      active = false;
    };
  }, []);

  // After a restart the screenshots of the restored waiting message come from the outbox.
  const restoredWaiting =
    state.kind === "queued" && pendingId !== null && pendingId === restoredId.current;
  const noShots = shots.length === 0;
  useEffect(() => {
    if (!restoredWaiting || !noShots) return;
    let active = true;
    feedbackPendingAttachments(pendingId).then(
      (list) => {
        if (active) setShots(parsePendingScreenshots(list));
      },
      () => undefined,
    );
    return () => {
      active = false;
    };
  }, [restoredWaiting, noShots, pendingId, setShots]);

  // A delivered message takes its screenshots along; the next one starts without any.
  const delivered = state.kind === "sent";
  useEffect(() => {
    if (delivered) setShots([]);
  }, [delivered, setShots]);

  useEffect(
    () =>
      subscribe("feedback-outbox", (raw) => {
        const next = parseOutboxEvent(raw, pendingId);
        if (next !== null) apply(next);
      }),
    [pendingId],
  );

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    field.current?.focus();
    return closeModal;
  }, []);

  useEffect(() => {
    saveDraft(draft);
  }, [draft]);

  // A failed or expired send answers at the end of the form ("Send again", "Copy text"), below
  // the fold in a short window or the popover, while the footer stays silent: scroll the form to
  // its end (only the form, the window around it stays put).
  useEffect(() => {
    const node = body.current;
    if (node !== null && (state.kind === "failed" || state.kind === "expired"))
      node.scrollTop = node.scrollHeight;
  }, [state.kind]);

  /** Takes a new state; a delivered message ends the draft (the receipt stays on screen). */
  function apply(next: SendState) {
    setState(next);
    if (next.kind === "sent") {
      const empty = parseDraft(null);
      saveDraft(empty);
      setDraft(empty);
      // The next message starts from nothing, its choices included (never preselected).
      setAttach(NO_ATTACHMENTS);
      setReply(NO_REPLY);
      setReplyTouched(false);
    }
  }

  // Waiting or receipt states survive edits; errors and the cooldown note give way to the next try.
  const settle = () => {
    setState((current) =>
      current.kind === "sending" || current.kind === "queued" ? current : IDLE,
    );
    setCopied(false);
  };

  const edit = (next: FeedbackDraft) => {
    setDraft(next);
    settle();
  };

  const choose = (next: Attachments) => {
    setAttach(next);
    settle();
  };

  const changeShots = (next: readonly Screenshot[]) => {
    setShots(next);
    settle();
  };

  const changeReply = (next: ReplyContact) => {
    setReply(next);
    settle();
  };

  const message: FeedbackMessage = {
    category: draft.category,
    text: draft.text,
    diagnostics,
    attach,
    reply,
    screenshots: shots,
  };
  const ready = canSendMessage(message);
  const replyInvalid = replyAddress(reply) === INVALID_REPLY;
  const tooLong = !fitsRelay(feedbackBody(message));
  const waiting = state.kind === "sending" || state.kind === "queued";
  const send = () => {
    if (!ready || waiting) {
      if (replyInvalid) setReplyTouched(true);
      return;
    }
    // A new id per send: the relay treats a repeat of an id as the same message.
    const id = newMessageId();
    setDraft({ ...draft, pendingId: id, pendingChoices: { attach, reply } });
    setState({ kind: "sending" });
    setCopied(false);
    feedbackSubmit(feedbackRelayUrl, feedbackSender, buildSubmission(message, id)).then(
      (raw) => {
        const next = parseSubmit(raw);
        if (next.kind !== "queued") setDraft(withoutPending);
        apply(next);
      },
      () => {
        setDraft(withoutPending);
        setState({ kind: "failed" });
      },
    );
  };

  const copy = () => {
    copyText(feedbackBody(message)).then(setCopied, () => {
      setCopied(false);
    });
  };

  const finish = () => {
    // Save directly: the dialog unmounts on close, before the save effect could run.
    const empty = parseDraft(null);
    saveDraft(empty);
    setDraft(empty);
    setShots([]);
    onClose();
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (event.key === "Escape") {
      // Handled here, so the shell does not also leave the settings page.
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    // Tab wraps inside the dialog through showModalWithOpener.
  };

  const prompt = t(draft.category === null ? "feedback.prompt" : PROMPTS[draft.category]);
  const sent = state.kind === "sent";
  const statusText = (() => {
    switch (state.kind) {
      case "sent":
        return t("feedback.thanks", { reference: state.reference });
      case "queued":
        return t("feedback.queued");
      case "cooldown":
        return t("feedback.cooldown", { seconds: String(state.waitSecs) });
      case "expired":
        return t("feedback.expired");
      case "failed":
        return t("feedback.failed");
      default:
        return "";
    }
  })();
  const keepsText = state.kind === "failed" || state.kind === "expired" || state.kind === "queued";
  return (
    <dialog
      ref={dialog}
      className="feedback"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-private`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      data-testid="feedback-dialog"
    >
      <form
        className="feedback__form"
        onSubmit={(event) => {
          event.preventDefault();
          if (sent) finish();
          else send();
        }}
      >
        <header
          className="feedback__header"
          data-tauri-drag-region="deep"
          data-testid="feedback-header"
        >
          <h2 className="feedback__title" id={`${ids}-title`} data-testid="feedback-title">
            {t("feedback.title")}
          </h2>
          <button
            type="button"
            className="feedback__close"
            aria-label={t("feedback.close")}
            title={t("feedback.close")}
            onClick={onClose}
            data-testid="feedback-close"
          >
            <Icon name="close" />
          </button>
        </header>

        <div className="feedback__body" ref={body}>
          <p className="feedback__private" id={`${ids}-private`} data-testid="feedback-private">
            <Icon name="lock" />
            <span>
              {t("feedback.private")}
              {privacyUrl !== "" && (
                <>
                  {" "}
                  <button
                    type="button"
                    className="feedback__link"
                    onClick={() => {
                      openUrl(privacyUrl).catch(() => undefined);
                    }}
                    data-testid="feedback-privacy"
                  >
                    {t("feedback.privacy")}
                  </button>
                </>
              )}
            </span>
          </p>

          <div
            className="feedback__categories"
            role="group"
            aria-labelledby={`${ids}-category`}
            data-testid="feedback-categories"
          >
            <span className="feedback__label" id={`${ids}-category`}>
              {t("feedback.category")}
            </span>
            <div className="feedback__chips">
              {CATEGORIES.map((category) => (
                <button
                  key={category}
                  type="button"
                  className="feedback__chip"
                  aria-pressed={draft.category === category}
                  onClick={() => {
                    edit({ ...draft, category: draft.category === category ? null : category });
                  }}
                  data-testid={`feedback-category-${category}`}
                >
                  {t(CATEGORY_LABELS[category])}
                </button>
              ))}
            </div>
          </div>

          <div className="feedback__field">
            <label className="feedback__label" htmlFor={`${ids}-text`}>
              {prompt}
            </label>
            <textarea
              ref={field}
              id={`${ids}-text`}
              className="input feedback__text"
              value={draft.text}
              rows={6}
              aria-describedby={`${ids}-short`}
              onChange={(event) => {
                edit({ ...draft, text: event.target.value });
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                  event.preventDefault();
                  send();
                }
              }}
              data-testid="feedback-text"
            />
            <p className="feedback__hint" id={`${ids}-short`}>
              {t("feedback.short")}
            </p>
          </div>

          {/* Screenshots first (#207); technical details and reply contact follow (#213). */}
          <Screenshots
            id={`${ids}-shots`}
            shots={shots}
            onChange={changeShots}
            locked={waiting}
            pasteTarget={dialog}
          />

          {diagnostics !== null && (
            <fieldset className="feedback__group" data-testid="feedback-details">
              <legend className="feedback__label">{t("feedback.details")}</legend>
              <Choice
                id={`${ids}-details`}
                label={t("feedback.detailsAttach")}
                hint={t("feedback.detailsHint")}
                checked={attach.details}
                onChange={(details) => {
                  choose({ ...attach, details });
                }}
                testId="feedback-details-toggle"
              />
              <Preview
                label={t("feedback.detailsPreview")}
                text={detailsText(diagnostics)}
                active={attach.details}
                testId="feedback-details-preview"
              />
              {diagnostics.log.length > 0 && (
                <>
                  <Choice
                    id={`${ids}-log`}
                    label={t("feedback.logAttach")}
                    hint={t("feedback.logHint")}
                    checked={attach.log}
                    onChange={(log) => {
                      choose({ ...attach, log });
                    }}
                    testId="feedback-log-toggle"
                  />
                  <Preview
                    label={t("feedback.logPreview")}
                    text={logText(diagnostics)}
                    active={attach.log}
                    scroll
                    testId="feedback-log-preview"
                  />
                </>
              )}
            </fieldset>
          )}

          <fieldset className="feedback__group" data-testid="feedback-contact">
            <legend className="feedback__label">{t("feedback.contact")}</legend>
            <Choice
              id={`${ids}-reply`}
              label={t("feedback.contactWanted")}
              hint={reply.enabled ? t("feedback.contactOn") : t("feedback.contactAnonymous")}
              checked={reply.enabled}
              asSwitch
              onChange={(enabled) => {
                changeReply({ ...reply, enabled });
                setReplyTouched(false);
              }}
              testId="feedback-contact-toggle"
            />
            {reply.enabled && (
              <div className="feedback__email">
                <label className="feedback__sublabel" htmlFor={`${ids}-email`}>
                  {t("feedback.contactEmail")}
                </label>
                <input
                  id={`${ids}-email`}
                  className="feedback__input"
                  type="email"
                  inputMode="email"
                  autoComplete="email"
                  spellCheck={false}
                  required
                  value={reply.email}
                  aria-invalid={replyTouched && replyInvalid}
                  aria-describedby={replyTouched && replyInvalid ? `${ids}-email-error` : undefined}
                  onChange={(event) => {
                    changeReply({ ...reply, email: event.target.value });
                  }}
                  onBlur={() => {
                    setReplyTouched(reply.email.trim() !== "");
                  }}
                  data-testid="feedback-contact-email"
                />
                {replyTouched && replyInvalid && (
                  <p
                    className="feedback__invalid"
                    id={`${ids}-email-error`}
                    data-testid="feedback-contact-invalid"
                  >
                    {t("feedback.contactInvalid")}
                  </p>
                )}
              </div>
            )}
          </fieldset>

          {tooLong && (
            <p className="feedback__invalid" data-testid="feedback-too-long">
              {t("feedback.tooLong")}
            </p>
          )}
          {keepsText && (
            <div className="feedback__outcome">
              {state.kind === "failed" && (
                <ErrorBar
                  message={t("feedback.failed")}
                  actionLabel={t("feedback.retry")}
                  onAction={send}
                  testId="feedback-error"
                />
              )}
              {state.kind === "expired" && (
                <button
                  type="button"
                  className="feedback__link"
                  onClick={send}
                  data-testid="feedback-resend"
                >
                  {t("feedback.retry")}
                </button>
              )}
              {canSend(draft.text) && (
                <button
                  type="button"
                  className="feedback__link"
                  onClick={copy}
                  data-testid="feedback-copy"
                >
                  {copied ? t("feedback.copied") : t("feedback.copy")}
                </button>
              )}
            </div>
          )}
        </div>

        <footer className="feedback__footer" data-testid="feedback-footer">
          <p
            className="feedback__status"
            role="status"
            data-state={state.kind}
            data-reference={state.kind === "sent" ? state.reference : undefined}
            data-testid="feedback-status"
          >
            {statusText}
          </p>
          <Button
            type="submit"
            variant="primary"
            className="feedback__send"
            disabled={!sent && (!ready || waiting)}
            aria-describedby={sent ? undefined : `${ids}-mailbox`}
            data-testid={sent ? "feedback-done" : "feedback-send"}
          >
            {sent
              ? t("feedback.done")
              : state.kind === "sending"
                ? t("feedback.sending")
                : t("feedback.send")}
          </Button>
          {/* After the receipt the form is empty again: "only what you see is sent" would
              describe nothing, so the hint goes until the next message. */}
          {!sent && (
            <p className="feedback__hint" id={`${ids}-mailbox`} data-testid="feedback-mailbox">
              {ready
                ? t("feedback.mailbox")
                : canSend(draft.text)
                  ? t("feedback.contactNeeded")
                  : t("feedback.empty")}
            </p>
          )}
        </footer>
      </form>
    </dialog>
  );
}

/**
 * One opt-in: a checkbox with its label and a quiet line read as its description. The hint sits
 * outside the label, so the accessible name stays short. `asSwitch` for an on/off setting that
 * reveals more fields (reply contact) rather than adding something to the mail.
 */
function Choice({
  id,
  label,
  hint,
  checked,
  asSwitch = false,
  onChange,
  testId,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint: string;
  readonly checked: boolean;
  readonly asSwitch?: boolean;
  readonly onChange: (checked: boolean) => void;
  readonly testId: string;
}) {
  return (
    <div className="feedback__choice">
      <input
        id={id}
        type="checkbox"
        role={asSwitch ? "switch" : undefined}
        checked={checked}
        aria-describedby={`${id}-hint`}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
        data-testid={testId}
      />
      <div className="feedback__choice-text">
        <label htmlFor={id}>{label}</label>
        <span className="feedback__hint" id={`${id}-hint`}>
          {hint}
        </span>
      </div>
    </div>
  );
}

/**
 * Exactly the text that is attached when the choice above is ticked, always visible, read as one
 * labelled region. Only a scrolling preview (log) is a tab stop, so it scrolls by keyboard.
 */
function Preview({
  label,
  text,
  active,
  scroll = false,
  testId,
}: {
  readonly label: string;
  readonly text: string;
  readonly active: boolean;
  readonly scroll?: boolean;
  readonly testId: string;
}) {
  return (
    <pre
      className={`feedback__preview${scroll ? " feedback__preview--scroll" : ""}`}
      role="region"
      aria-label={label}
      tabIndex={scroll ? 0 : undefined}
      data-active={active}
      data-testid={testId}
    >
      {text}
    </pre>
  );
}
