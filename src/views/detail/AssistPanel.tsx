// AI Assist on the question card (#338): a chat with the user's own agent (Claude Code, Gemini
// CLI or Codex, picked in the settings, #425) about one question. The chat lives only in this component's memory; the AI fills the answer draft and the
// human sends it with an explicit OK. Without an agent or in the store build only a hint shows.

import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import {
  agentChatSend,
  agentChatStart,
  agentChatStop,
  agentErrorReason,
  agentParseDraft,
  agentStatus,
  onAgentChatEvent,
  type AgentStatus,
} from "../../core/agent";
import {
  getIssueComments,
  getSettings,
  openUrl,
  saveSettings,
  type IssueTarget,
} from "../../core/api";
import { AGENT_NAME, modelLabel } from "../../core/aiModels";
import { projectUrl } from "../../core/buildConfig";
import type { QuestionEntry } from "../../core/types";
import { lang, t, type MessageKey } from "../../i18n";
import { issueLanguageText, resolveAiLanguage, type AiPromptSource } from "../../question/aiPrompt";
import type { AnswerValue, QuestionBlock } from "../../question/types";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  CHAT_STARTED,
  answerLineToValue,
  assistMode,
  assistQuestion,
  chatContext,
  chatReducer,
  lastAssistantText,
  stripDraft,
  type ChatAction,
  type ChatState,
} from "./assist";
import { Markdown } from "./MarkdownText";
import { Button } from "../../ui/Button";
import { InlineText } from "../../ui/InlineText";

type DraftState = "ok" | "mismatch";

const REASON_TEXT: Readonly<Record<string, MessageKey>> = {
  consent_missing: "assist.consentMissing",
  not_installed: "assist.notInstalled",
  not_logged_in: "assist.notLoggedIn",
  not_running: "assist.ended",
  send_failed: "assist.sendFailed",
};

function reasonText(err: unknown, fallback: MessageKey): string {
  const reason = agentErrorReason(err);
  return t((reason === null ? undefined : REASON_TEXT[reason]) ?? fallback);
}

/**
 * State of the AI chat on one question card. `onApply` puts a drafted value into the answer
 * selection; it never sends anything.
 */
export function useAssist(
  target: IssueTarget,
  entry: QuestionEntry,
  block: QuestionBlock | undefined,
  onApply: (number: number, value: AnswerValue) => void,
) {
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [consent, setConsent] = useState(false);
  const [includeSummary, setIncludeSummary] = useState(true);
  const [openFor, setOpenFor] = useState<number | null>(null);
  const [chat, setChat] = useState<ChatState>(CHAT_STARTED);
  const [error, setError] = useState<string | null>(null);
  /** The model that was unavailable for this chat, if any (#341). */
  const [modelNote, setModelNote] = useState<string | null>(null);
  const [drafted, setDrafted] = useState<Readonly<Record<number, DraftState>>>({});
  const [summaries, setSummaries] = useState<Readonly<Record<number, string>>>({});
  const [consentFor, setConsentFor] = useState<number | null>(null);
  const [consentBusy, setConsentBusy] = useState(false);
  const [consentFailed, setConsentFailed] = useState(false);
  /** The chat is shown in its own large view instead of inside the card. */
  const [expanded, setExpanded] = useState(false);
  /** The message being typed; kept here so it survives switching between card and view. */
  const [input, setInput] = useState("");
  /** The answer line of the last draft per question, shown in the large view. */
  const [draftLines, setDraftLines] = useState<Readonly<Record<number, string>>>({});

  // Session counter: answers of an older start are ignored. The gate drops events until the new
  // chat reports `started` (a late `ended` of the replaced chat must not end the new one).
  const session = useRef(0);
  const gate = useRef(false);
  const open = useRef(false);
  const applyRef = useRef(onApply);
  useEffect(() => {
    applyRef.current = onApply;
  }, [onApply]);

  useEffect(() => {
    let live = true;
    agentStatus().then(
      (next) => {
        if (live) setStatus(next);
      },
      () => {
        if (live) setStatus({ state: "not_installed", kind: "claude_code" });
      },
    );
    getSettings().then(
      (settings) => {
        if (!live) return;
        setConsent(settings.ai?.agent_consent === true);
        setIncludeSummary(settings.ai?.append_summary !== false);
      },
      () => {
        // Without settings the consent stays off; the dialog asks and saves it.
      },
    );
    const unsubscribe = onAgentChatEvent((event) => {
      if (!gate.current) {
        if (event.type === "started") gate.current = true;
        return;
      }
      setChat((state) => chatReducer(state, { type: "event", event }));
    });
    return () => {
      live = false;
      unsubscribe();
      // The chat belongs to this card; leaving it ends the chat (nothing is kept).
      if (open.current) void agentChatStop().catch(() => undefined);
    };
  }, []);

  const dispatch = useCallback((action: ChatAction) => {
    setChat((state) => chatReducer(state, action));
  }, []);

  const start = useCallback(
    async (number: number) => {
      const question = assistQuestion(number, block, entry);
      if (question === undefined) return;
      session.current += 1;
      const mine = session.current;
      gate.current = false;
      open.current = true;
      setInput((current) => (openFor === number ? current : ""));
      setOpenFor(number);
      setChat(CHAT_STARTED);
      setError(null);
      setModelNote(null);
      setDrafted((current) => {
        return Object.fromEntries(
          Object.entries(current).filter(([key]) => Number(key) !== number),
        );
      });
      await agentChatStop().catch(() => undefined);
      // Same language as the copyable prompt ("Clarify with AI").
      const [comments, settings] = await Promise.all([
        getIssueComments(target).catch(() => entry.comments),
        getSettings().catch(() => undefined),
      ]);
      if (mine !== session.current) return;
      const source: AiPromptSource = {
        repo: entry.repo,
        number: entry.number,
        title: entry.title,
        url: entry.url,
        body: entry.body,
        comments,
        block,
      };
      const language = resolveAiLanguage(settings?.ai, lang, issueLanguageText(source)).name;
      gate.current = false;
      try {
        const fallback = await agentChatStart({
          repo: entry.repo,
          issue_number: entry.number,
          issue_title: entry.title,
          question: assistQuestion(number, block, { ...entry, comments }) ?? question,
          language,
        });
        if (mine === session.current && fallback !== null) {
          setModelNote(
            t("assist.modelFallback", {
              requested: fallback.requested,
              model: modelLabel(fallback.model),
            }),
          );
        }
      } catch (err) {
        if (mine !== session.current) return;
        const reason = agentErrorReason(err);
        if (reason === "consent_missing") setConsent(false);
        if (reason === "not_installed" || reason === "not_logged_in") {
          // The agent may have been switched in the meantime: ask again which one and why.
          agentStatus().then(setStatus, () => undefined);
        }
        if (reason === "store_build") setStatus({ state: "unavailable_in_store" });
        setError(reasonText(err, "assist.startFailed"));
        setChat((state) => ({ ...state, streaming: false, failed: true }));
      }
    },
    [block, entry, target, openFor],
  );

  const close = useCallback(() => {
    session.current += 1;
    gate.current = false;
    open.current = false;
    setOpenFor(null);
    setExpanded(false);
    setInput("");
    setError(null);
    void agentChatStop().catch(() => undefined);
  }, []);

  const toggle = useCallback(
    (number: number) => {
      if (openFor === number) {
        close();
        return;
      }
      if (!consent) {
        setConsentFailed(false);
        setConsentFor(number);
        return;
      }
      void start(number);
    },
    [openFor, consent, close, start],
  );

  const acceptConsent = useCallback(async () => {
    if (consentFor === null || consentBusy) return;
    setConsentBusy(true);
    setConsentFailed(false);
    try {
      const settings = await getSettings();
      const ai = settings.ai ?? { language: "app", custom_language: "" };
      await saveSettings({ ...settings, ai: { ...ai, agent_consent: true } });
      const number = consentFor;
      setConsent(true);
      setConsentFor(null);
      setConsentBusy(false);
      void start(number);
    } catch {
      setConsentBusy(false);
      setConsentFailed(true);
    }
  }, [consentFor, consentBusy, start]);

  const cancelConsent = useCallback(() => {
    setConsentFor(null);
    setConsentBusy(false);
  }, []);

  const submit = useCallback(
    (text: string) => {
      const message = text.trim();
      if (message === "" || chat.streaming || chat.ended) return false;
      setError(null);
      dispatch({ type: "user", text: message });
      const mine = session.current;
      agentChatSend(message).catch((err: unknown) => {
        if (mine !== session.current) return;
        dispatch({ type: "send_failed" });
        setError(reasonText(err, "assist.sendFailed"));
      });
      return true;
    },
    [chat.streaming, chat.ended, dispatch],
  );

  // A finished reply may carry an answer draft: fill it in, never send it.
  const wasStreaming = useRef(false);
  useEffect(() => {
    const was = wasStreaming.current;
    wasStreaming.current = chat.streaming;
    if (!was || chat.streaming || openFor === null) return;
    const question = assistQuestion(openFor, block, entry);
    const text = lastAssistantText(chat);
    if (question === undefined || text === "") return;
    const mine = session.current;
    agentParseDraft(text).then(
      (draft) => {
        if (draft === null || mine !== session.current) return;
        const value = answerLineToValue(question, draft.answer_line);
        if (value === undefined || (block === undefined && value.kind !== "text")) {
          setDrafted((current) => ({ ...current, [question.number]: "mismatch" }));
          return;
        }
        applyRef.current(question.number, value);
        setSummaries((current) => ({ ...current, [question.number]: draft.free_text }));
        setDraftLines((current) => ({ ...current, [question.number]: draft.answer_line.trim() }));
        setDrafted((current) => ({ ...current, [question.number]: "ok" }));
      },
      () => {
        // Not parsable: the reply stays a plain chat message.
      },
    );
  }, [chat, openFor, block, entry]);

  const summaryList = useMemo(
    () => Object.values(summaries).filter((s) => s.trim() !== ""),
    [summaries],
  );

  return {
    mode: assistMode(status, consent),
    /** Product name of the agent the chat runs on (#425). */
    agentName: AGENT_NAME[status !== null && "kind" in status ? status.kind : "claude_code"],
    openFor,
    chat,
    error,
    modelNote,
    drafted,
    draftLines,
    /** What the chat is about, for the head of the large view. */
    context: chatContext(openFor, block, entry),
    expanded,
    setExpanded,
    input,
    setInput,
    summaries: summaryList,
    includeSummary,
    setIncludeSummary,
    consentFor,
    consentBusy,
    consentFailed,
    toggle,
    close,
    restart: () => {
      if (openFor !== null) void start(openFor);
    },
    submit,
    acceptConsent,
    cancelConsent,
  };
}

export type Assist = ReturnType<typeof useAssist>;

/** "Discuss with AI" next to "Explain in more detail"; opens and closes the chat of one question. */
export function AssistToggle({
  number,
  open,
  panelId,
  onToggle,
}: {
  readonly number: number | "free";
  readonly open: boolean;
  readonly panelId: string;
  readonly onToggle: () => void;
}) {
  const n = String(number);
  return (
    <button
      type="button"
      className={`detail-explain__toggle${open ? " detail-explain__toggle--assist" : ""}`}
      aria-expanded={open}
      aria-controls={open ? panelId : undefined}
      title={t("assist.toggleHint")}
      onClick={onToggle}
      data-testid={`detail-assist-toggle-${n}`}
    >
      <Icon name="chat" />
      {t("assist.toggle")}
    </button>
  );
}

interface ChatProps {
  readonly id: string;
  readonly number: number;
  readonly freeComment?: boolean;
  readonly assist: Assist;
  readonly canSend: boolean;
  readonly sending: boolean;
  readonly onSend: () => void;
}

/**
 * The chat of one question, inside the card or, after "Open large", in its own view. Both show the
 * same chat; switching keeps the messages and the text being typed.
 */
export function AssistPanel(props: ChatProps) {
  if (!props.assist.expanded) return <AssistChat {...props} large={false} />;
  return (
    <AssistChatView assist={props.assist}>
      <AssistChat {...props} large />
    </AssistChatView>
  );
}

/** The large chat view: a sheet over the card with the question as context above the chat. */
function AssistChatView({
  assist,
  children,
}: {
  readonly assist: Assist;
  readonly children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const { context, setExpanded } = assist;

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    // The modal takes the focus to its first control; the chat input is where typing goes on.
    node.querySelector("textarea")?.focus();
    return closeModal;
  }, []);

  return (
    <dialog
      ref={dialog}
      className="detail-assist-view"
      aria-labelledby={titleId}
      onCancel={(event) => {
        // Escape brings the chat back into the card; it does not end it.
        event.preventDefault();
        setExpanded(false);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") event.stopPropagation();
      }}
      data-testid="detail-assist-view"
    >
      <header className="detail-assist-view__head" data-testid="detail-assist-view-head">
        <p className="detail-assist-view__meta" data-testid="detail-assist-view-issue">
          {context === null ? "" : `${context.repo} · ${context.issue}`}
        </p>
        <h2 className="detail-assist-view__title" id={titleId}>
          {context?.question === undefined
            ? t("assist.viewFree")
            : t("assist.viewQuestion", { n: String(context.question.number) })}
        </h2>
        {context?.question !== undefined && (
          <div className="detail-assist-view__question" data-testid="detail-assist-view-question">
            <Markdown
              text={context.question.text}
              withoutQuestions={false}
              testId="detail-assist-view-question-text"
            />
            {(context.question.kind === "single" || context.question.kind === "multiple") && (
              <ul className="detail-assist-view__options">
                {context.question.options.map((option) => (
                  <li key={option.key}>
                    <strong>{option.key})</strong> <InlineText text={option.label} />
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </header>
      {children}
    </dialog>
  );
}

function AssistChat({
  id,
  number,
  freeComment = false,
  assist,
  canSend,
  sending,
  onSend,
  large,
}: ChatProps & { readonly large: boolean }) {
  const { chat, error, modelNote } = assist;
  const text = assist.input;
  const setText = assist.setInput;
  const log = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const inputId = useId();
  const n = String(number);
  const panelLabel = freeComment ? t("assist.toggle") : t("assist.panel", { n });
  const panelTestId = freeComment ? "free" : n;
  const drafted = assist.drafted[number];
  const draftLine = freeComment ? undefined : assist.draftLines[number];
  const last = chat.messages.at(-1);
  const waiting = chat.streaming && last?.role !== "assistant";

  useEffect(() => {
    const node = log.current;
    if (node !== null) node.scrollTop = node.scrollHeight;
  }, [chat.messages, waiting]);

  useEffect(() => {
    input.current?.focus();
  }, []);

  const submit = () => {
    if (assist.submit(text)) setText("");
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    if (event.metaKey || event.ctrlKey) {
      // The card's Cmd/Ctrl+Enter sends the answer; inside the chat it sends the message.
      event.preventDefault();
      submit();
    } else if (!event.shiftKey) {
      event.preventDefault();
      submit();
    }
  };

  let statusText = "";
  if (waiting)
    statusText =
      chat.messages.length === 0
        ? t("assist.starting", { agent: assist.agentName })
        : t("assist.thinking", { agent: assist.agentName });
  else if (chat.ended) statusText = t("assist.ended");
  else if (chat.failed && error === null) statusText = t("assist.turnFailed");

  return (
    <section
      id={id}
      className={`detail-assist${large ? " detail-assist--large" : ""}`}
      aria-label={panelLabel}
      data-testid={`detail-assist-panel-${panelTestId}`}
    >
      <div className="detail-assist__head">
        <span className="detail-assist__title">
          <Icon name="chat" />
          {panelLabel}
        </span>
        <span className="detail-assist__tools">
          {(chat.ended || chat.failed) && (
            <button
              type="button"
              className="detail-assist__tool"
              onClick={assist.restart}
              data-testid="detail-assist-restart"
            >
              {t("assist.restart")}
            </button>
          )}
          <button
            type="button"
            className="detail-assist__tool detail-assist__tool--icon"
            aria-label={large ? t("assist.collapse") : t("assist.expand")}
            title={large ? t("assist.collapse") : t("assist.expand")}
            onClick={() => {
              assist.setExpanded(!large);
            }}
            data-testid={large ? "detail-assist-collapse" : "detail-assist-expand"}
          >
            <Icon name={large ? "restore" : "maximize"} />
          </button>
          <button
            type="button"
            className="detail-assist__tool detail-assist__tool--icon"
            aria-label={t("assist.close")}
            title={t("assist.close")}
            onClick={assist.close}
            data-testid="detail-assist-close"
          >
            <Icon name="close" />
          </button>
        </span>
      </div>

      <div
        className="detail-assist__log"
        ref={log}
        role="log"
        aria-live="polite"
        aria-busy={chat.streaming}
        tabIndex={0}
        data-testid="detail-assist-messages"
      >
        {chat.messages.map((message, i) => {
          const shown = message.role === "assistant" ? stripDraft(message.text) : message.text;
          if (shown === "") return null;
          return (
            <div
              // eslint-disable-next-line react-x/no-array-index-key -- the log only grows and never reorders
              key={i}
              className={`detail-assist__message detail-assist__message--${message.role}`}
              data-testid={`detail-assist-message-${String(i)}`}
            >
              <span className="detail-assist__who">
                {message.role === "user" ? t("assist.you") : assist.agentName}
              </span>
              {message.role === "assistant" ? (
                <Markdown
                  text={shown}
                  withoutQuestions={false}
                  testId={`detail-assist-message-${String(i)}-body`}
                />
              ) : (
                <p className="detail-assist__text">{shown}</p>
              )}
            </div>
          );
        })}
        {statusText !== "" && (
          <p
            className={`detail-assist__status${waiting ? " detail-assist__status--busy" : ""}`}
            data-testid="detail-assist-status"
          >
            {statusText}
          </p>
        )}
      </div>

      {modelNote !== null && (
        <p className="detail-assist__status" role="status" data-testid="detail-assist-model-note">
          {modelNote}
        </p>
      )}

      {error !== null && (
        <ErrorBar
          message={error}
          actionLabel={t("assist.restart")}
          onAction={assist.restart}
          testId="detail-assist-error"
        />
      )}

      {drafted === "ok" && (
        <div className="detail-assist__draft" role="status" data-testid="detail-assist-draft">
          <div className="detail-assist__draft-text">
            <strong>{t("assist.draftTitle")}</strong>
            <span>{large ? t("assist.draftTextLarge") : t("assist.draftText")}</span>
            {large && draftLine !== undefined && draftLine !== "" && (
              <code className="detail-assist__draft-line" data-testid="detail-assist-draft-line">
                {draftLine}
              </code>
            )}
          </div>
          <Button
            variant="primary"
            busy={sending}
            disabled={!sending && !canSend}
            aria-busy={sending}
            onClick={onSend}
            data-testid="detail-assist-send"
          >
            <Icon name="check" />
            {t("assist.send")}
          </Button>
        </div>
      )}
      {drafted === "mismatch" && (
        <p className="detail-assist__mismatch" role="status" data-testid="detail-assist-mismatch">
          {t("assist.draftMismatch")}
        </p>
      )}

      <form
        className="detail-assist__form"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
        data-testid="detail-assist-form"
      >
        <label className="visually-hidden" htmlFor={inputId}>
          {t("assist.inputLabel", { agent: assist.agentName })}
        </label>
        <textarea
          id={inputId}
          ref={input}
          className="input detail-textarea detail-assist__input"
          rows={large ? 3 : 2}
          placeholder={t("assist.inputPlaceholder")}
          value={text}
          disabled={chat.ended}
          onChange={(event) => {
            setText(event.target.value);
          }}
          onKeyDown={onKeyDown}
          data-testid="detail-assist-input"
        />
        <Button
          type="submit"
          variant="secondary"
          className="detail-assist__submit"
          disabled={chat.streaming || chat.ended || text.trim() === ""}
          data-testid="detail-assist-submit"
        >
          {t("assist.submit")}
        </Button>
      </form>
    </section>
  );
}

/** Instead of the chat: how to get the picked agent ready, or (store build) where the chat is. */
export function AssistHint({ assist }: { readonly assist: Assist }) {
  const { mode, agentName } = assist;
  if (mode !== "not_installed" && mode !== "not_logged_in" && mode !== "store") return null;
  let text = t("assist.hintStore");
  if (mode === "not_installed") text = t("assist.hintMissing", { agent: agentName });
  else if (mode === "not_logged_in") text = t("assist.hintLogin", { agent: agentName });
  return (
    <p className="detail-assist-hint" data-testid="detail-assist-hint">
      <Icon name="chat" />
      <span>
        {text}
        {mode === "store" && (
          <>
            {" "}
            <button
              type="button"
              className="detail-assist-hint__link"
              onClick={() => {
                void openUrl(projectUrl).catch(() => undefined);
              }}
              data-testid="detail-assist-direct-link"
            >
              {t("assist.hintStoreLink")}
            </button>
          </>
        )}
      </span>
    </p>
  );
}

/** Below the note: whether the chat summaries go along, collapsed, with this answer. */
export function AssistSummaryToggle({ assist }: { readonly assist: Assist }) {
  if (assist.summaries.length === 0) return null;
  return (
    <label className="detail-assist-summary" data-testid="detail-assist-summary">
      <input
        type="checkbox"
        className="detail-next__box"
        checked={assist.includeSummary}
        onChange={(event) => {
          assist.setIncludeSummary(event.target.checked);
        }}
        data-testid="detail-assist-summary-toggle"
      />
      {t("assist.summaryToggle")}
    </label>
  );
}

/** One-time consent before any issue content goes to the AI provider. */
export function AssistConsentDialog({ assist }: { readonly assist: Assist }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const pending = assist.consentFor !== null;

  useEffect(() => {
    const node = dialog.current;
    if (!pending || node === null) return;
    const closeModal = showModalWithOpener(node);
    return closeModal;
  }, [pending]);

  if (!pending) return null;
  return (
    <dialog
      ref={dialog}
      className="detail-assist-consent"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      onCancel={(event) => {
        event.preventDefault();
        assist.cancelConsent();
      }}
      onKeyDown={(event) => {
        // Escape closes the dialog only, not the question card behind it.
        if (event.key === "Escape") event.stopPropagation();
      }}
      data-testid="detail-assist-consent"
    >
      <h2 className="detail-assist-consent__title" id={`${ids}-title`}>
        {t("assist.consentTitle")}
      </h2>
      <p className="detail-assist-consent__text" id={`${ids}-text`}>
        {t("assist.consentText", { agent: assist.agentName })}
      </p>
      <p className="detail-assist-consent__hint">{t("assist.consentHint")}</p>
      {assist.consentFailed && (
        <ErrorBar message={t("assist.consentFailed")} testId="detail-assist-consent-error" />
      )}
      <div className="detail-assist-consent__actions">
        <Button
          variant="secondary"
          onClick={assist.cancelConsent}
          busy={assist.consentBusy}
          data-testid="detail-assist-consent-cancel"
        >
          {t("assist.consentCancel")}
        </Button>
        <Button
          variant="primary"
          onClick={() => {
            void assist.acceptConsent();
          }}
          busy={assist.consentBusy}
          data-testid="detail-assist-consent-accept"
        >
          {t("assist.consentAccept")}
        </Button>
      </div>
    </dialog>
  );
}
