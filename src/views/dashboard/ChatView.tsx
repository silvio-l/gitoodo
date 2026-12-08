// Orchestrator chat (#309): the user's own Claude Code session with Gitoodo's ledger tools.
// Messages and compact tool rows in a log, a composer below (Enter sends, Shift+Enter breaks the
// line). Its own top tab in orchestrator mode (#379); switching tabs keeps the session, the log and
// the unsent draft, the session runs until it is stopped.

import { useCallback, useEffect, useMemo, useRef } from "react";
import { modelLabel } from "../../core/aiModels";
import { t, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon, type IconName } from "../../ui/Icon";
import { Notice } from "../../ui/Notice";
import { ViewHeader } from "../../ui/ViewHeader";
import { HelpLink } from "../help/HelpLink";
import { TAB_TOPICS } from "../help/topics";
import { AgentSessionButton } from "../agentSession/AgentSessionButton";
import { useSessionContext } from "../agentSession/sessionStore";
import { Markdown } from "../detail/MarkdownText";
import { syncErrors } from "../status/useHealth";
import { ChatComposer } from "./ChatComposer";
import { ChatDoctor } from "./ChatDoctor";
import { ChatProposal } from "./ChatProposal";
import { ToolRow } from "./ChatTool";
import { failureHasLog, failureText } from "./chatFailure";
import {
  canSend,
  hasConversation,
  isProposal,
  isRunning,
  SCOPE_ALL,
  scopeTarget,
  type ChatEntry,
  type ChatState,
} from "./chat";
import {
  clearChat,
  keepChatDraft,
  runDoctor,
  sendChat,
  setChatScope,
  startChat,
  stopChat,
  unsentMessage,
  useChat,
  useChatDraft,
  useChatModelNote,
  useChatScope,
} from "./chatStore";
import { lastDoctorKey, logScrollTop } from "./chat";
import type { DoctorSync } from "./doctorRun";
import { commandMessage } from "./triggers";
import { Button } from "../../ui/Button";
import "../detail/DetailView.css";
import "./ChatView.css";

/**
 * What the chat looks at (#339), shown only while it is narrowed to one repository or item: the
 * default (every repository) asks nothing of the user (#931). The chip widens back to all.
 */
function ContextBar() {
  const scope = useChatScope();
  const target = scopeTarget(scope);
  const session = scope.kind === "all" ? null : { account: scope.account, repo: scope.repo };
  useSessionContext(session);
  if (target === null) return null;
  return (
    <div className="chat__context" data-testid="chat-context">
      <div className="chat__scope">
        <span className="chat__context-label">{t("dashboard.chatScope")}</span>
        <span className="chat-chip chat-chip--narrowed" data-testid="chat-scope">
          <span className="chat-chip__text">{target}</span>
          <button
            type="button"
            className="chat-chip__clear"
            title={t("dashboard.chatScopeClear")}
            aria-label={t("dashboard.chatScopeClear")}
            onClick={() => {
              setChatScope(SCOPE_ALL);
            }}
            data-testid="chat-scope-clear"
          >
            <svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true">
              <path d="M3 3l6 6M9 3l-6 6" />
            </svg>
          </button>
        </span>
        {session !== null && (
          <AgentSessionButton target={session} testId="chat-agent-session" compact />
        )}
      </div>
    </div>
  );
}

function statusText(state: ChatState): string {
  switch (state.phase) {
    case "idle":
      return t("dashboard.chatStatusIdle");
    case "starting":
      return t("dashboard.chatStatusStarting");
    case "ready":
      return t("dashboard.chatStatusReady");
    case "busy":
      return t("dashboard.chatStatusBusy");
    case "ended":
      return state.exitCode === null || state.exitCode === 0
        ? t("dashboard.chatStatusEnded")
        : t("dashboard.chatStatusEndedCode", { code: state.exitCode });
    case "failed":
      return t("dashboard.chatStatusFailed");
  }
}

/** A starter of the empty chat: a command or a first question, one click away. */
interface Starter {
  readonly id: string;
  readonly icon: IconName;
  readonly label: MessageKey;
  /** The command it runs, shown as a code hint; `null` for a plain question. */
  readonly command: string | null;
}

const STARTERS: readonly Starter[] = [
  { id: "status", icon: "overview", label: "chatTriggers.starterStatus", command: "/status" },
  { id: "doctor", icon: "health", label: "chatTriggers.starterDoctor", command: "/doctor" },
  { id: "waiting", icon: "inbox", label: "chatTriggers.starterWaiting", command: null },
  { id: "questions", icon: "help", label: "chatTriggers.starterQuestions", command: "/questions" },
];

/** Context of a command sent without an argument: it names no repo, host or file. */
const NO_REFS = { repos: [], focus: null, files: {}, hosts: [] } as const;

/**
 * The empty log: a short welcome and starters. The system check runs in the app, so it works
 * before the session is ready; the others are sent and wait for it.
 */
function Welcome({ ready, onDoctor }: { readonly ready: boolean; readonly onDoctor: () => void }) {
  const start = (starter: Starter) => {
    switch (starter.id) {
      case "doctor":
        onDoctor();
        return;
      default:
        sendChat(commandMessage(starter.id, "", NO_REFS));
    }
  };
  return (
    <li className="chat__empty" data-testid="chat-empty">
      <div className="chat-welcome">
        <span className="chat-welcome__mark" aria-hidden="true">
          <Icon name="chat" />
        </span>
        <h3 className="chat-welcome__title">{t("chatTriggers.welcomeTitle")}</h3>
        <p className="chat-welcome__text">{t("chatTriggers.welcomeText")}</p>
        <ul className="chat-welcome__starters" aria-label={t("chatTriggers.startersLabel")}>
          {STARTERS.map((starter) => (
            <li key={starter.id}>
              <button
                type="button"
                className="chat-starter"
                disabled={starter.id !== "doctor" && !ready}
                onClick={() => {
                  start(starter);
                }}
                data-testid={`chat-starter-${starter.id}`}
              >
                <span className="chat-starter__icon" aria-hidden="true">
                  <Icon name={starter.icon} />
                </span>
                <span className="chat-starter__label">{t(starter.label)}</span>
                {starter.command !== null && (
                  <code className="chat-starter__code" aria-hidden="true">
                    {starter.command}
                  </code>
                )}
              </button>
            </li>
          ))}
        </ul>
      </div>
    </li>
  );
}

function Entry({
  entry,
  proposals,
  onRecheck,
  ready,
  latestTurn,
}: {
  readonly entry: ChatEntry;
  readonly proposals: ChatState["proposals"];
  readonly onRecheck: (key: number) => void;
  /** The session takes a message now: an unsent one can go again. */
  readonly ready: boolean;
  readonly latestTurn: boolean;
}) {
  switch (entry.kind) {
    case "user": {
      const id = `chat-message-${String(entry.key)}`;
      return (
        <li className="chat-msg chat-msg--user" data-testid={id}>
          <span className="visually-hidden">{t("dashboard.chatYou")}: </span>
          <p className="chat-msg__text">{entry.text}</p>
          {entry.unsent === true && (
            <p className="chat-msg__unsent" data-testid={`${id}-unsent`}>
              <span>{t("dashboard.chatUnsent")}</span>
              <Button
                variant="secondary"
                className="chat-msg__resend"
                disabled={!ready}
                data-testid={`${id}-resend`}
                onClick={() => {
                  sendChat(entry.text, entry.key);
                }}
              >
                {t("dashboard.chatResend")}
              </Button>
            </p>
          )}
        </li>
      );
    }
    case "doctor":
      return (
        <ChatDoctor
          entryKey={entry.key}
          report={entry.report}
          onRecheck={() => {
            onRecheck(entry.key);
          }}
        />
      );
    case "assistant":
      return (
        <li
          className="chat-msg chat-msg--assistant"
          data-testid={`chat-message-${String(entry.key)}`}
        >
          <span className="chat-msg__author">
            <span className="chat-msg__avatar" aria-hidden="true" />
            {t("dashboard.chatAssistant")}
            <span className="visually-hidden">: </span>
          </span>
          <Markdown
            text={entry.text}
            withoutQuestions={false}
            testId={`chat-message-text-${String(entry.key)}`}
          />
        </li>
      );
    case "tool":
      if (!isProposal(entry)) return <ToolRow entry={entry} />;
      return (
        <>
          <ToolRow entry={entry} />
          <li className="chat-proposal-row">
            <ChatProposal
              entryKey={entry.key}
              toolId={entry.toolId}
              card={proposals[entry.toolId]}
            />
          </li>
        </>
      );
    case "empty_reply":
      return <li className="chat-turn-notice">{t("dashboard.chatEmptyReply")}</li>;
    case "turn_limit":
      return (
        <li className="chat-turn-notice">
          <span>{t("dashboard.chatTurnLimit")}</span>
          {latestTurn && (
            <Button
              variant="secondary"
              disabled={!ready}
              data-testid={`chat-continue-${String(entry.key)}`}
              onClick={() => {
                sendChat(t("dashboard.chatContinue"));
              }}
            >
              {t("dashboard.chatContinue")}
            </Button>
          )}
        </li>
      );
    case "turn_error":
      return (
        <li className="chat-turn-error" data-testid={`chat-turn-error-${String(entry.key)}`}>
          <span className="chat-turn-error__mark" aria-hidden="true">
            !
          </span>
          <span>{entry.text === "" ? t("dashboard.chatTurnError") : entry.text}</span>
        </li>
      );
  }
}

export function ChatView() {
  const chat = useChat();
  const modelNote = useChatModelNote();
  const draft = useChatDraft();
  const log = useRef<HTMLOListElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const latestTurnEntry = chat.entries.findLast((entry) => entry.kind !== "doctor");
  const running = isRunning(chat);
  const unsent = unsentMessage(chat);
  const sendable = canSend(chat, draft);

  // Newest at the bottom: follow it as messages arrive, and as a proposal card fills in.
  const loadedCards = Object.values(chat.proposals).filter((card) => card.view !== null).length;
  useEffect(() => {
    const list = log.current;
    if (list === null) return;
    const block = lastDoctorKey(chat.entries);
    const head =
      block === null
        ? null
        : list.querySelector<HTMLElement>(`[data-testid="chat-doctor-${String(block)}"]`);
    list.scrollTop = logScrollTop({
      scrollTop: list.scrollTop,
      scrollHeight: list.scrollHeight,
      headOffset:
        head === null ? null : head.getBoundingClientRect().top - list.getBoundingClientRect().top,
    });
  }, [chat.entries, loadedCards]);

  // Ready for the next message: the cursor goes back to the composer. Only on the change to
  // "ready", never on mount: arrowing through the tabs must keep the focus in the tab list.
  const lastPhase = useRef(chat.phase);
  useEffect(() => {
    if (chat.phase === "ready" && lastPhase.current !== "ready") input.current?.focus();
    lastPhase.current = chat.phase;
  }, [chat.phase]);

  // `/doctor` reads the same sync state as the Status view's health model.
  const { accounts, snapshots, statuses, lastSuccessAt, running: syncing } = useSync();
  const doctorSources = useMemo<DoctorSync>(
    () => ({
      sync: {
        lastSuccessAt,
        running: syncing,
        errors: syncErrors(accounts, snapshots, statuses),
      },
      accounts: accounts.map((a) => ({ id: a.id, label: a.label })),
    }),
    [accounts, snapshots, statuses, lastSuccessAt, syncing],
  );
  const doctor = useCallback(() => {
    runDoctor(doctorSources);
  }, [doctorSources]);
  const recheck = useCallback(
    (key: number) => {
      runDoctor(doctorSources, key);
    },
    [doctorSources],
  );

  const showIdle = chat.phase === "idle" && chat.entries.length === 0;
  const conversation = hasConversation(chat.entries);

  return (
    <section className="chat" aria-labelledby="chat-headline" data-testid="chat-panel">
      <ViewHeader
        className="chat__head"
        id="chat-headline"
        testId="chat-headline"
        title={t("dashboard.chatTitle")}
        subtitle={t("dashboard.chatSubtitle")}
      >
        <span
          className={`chat__status chat__status--${chat.phase}`}
          role="status"
          data-testid="chat-status"
        >
          {statusText(chat)}
        </span>
        {running ? (
          <div className="chat__actions">
            <Button
              variant="secondary"
              onClick={stopChat}
              disabled={chat.phase === "starting"}
              data-testid="chat-stop"
            >
              {t("dashboard.chatStop")}
            </Button>
          </div>
        ) : (
          !showIdle && (
            <div className="chat__actions">
              <Button
                variant="secondary"
                onClick={startChat}
                title={
                  chat.sessionId !== null && conversation
                    ? t("dashboard.chatResumeHint")
                    : undefined
                }
                data-testid="chat-restart"
              >
                {t(conversation ? "dashboard.chatResume" : "dashboard.chatStart")}
              </Button>
              {chat.entries.length > 0 && (
                <Button variant="secondary" onClick={clearChat} data-testid="chat-clear">
                  {t("dashboard.chatClear")}
                </Button>
              )}
            </div>
          )
        )}
        <HelpLink
          target={{ topic: TAB_TOPICS.chat }}
          about={t("shell.tabChat")}
          testId="chat-help"
        />
      </ViewHeader>

      <ContextBar />

      {modelNote !== null && (
        <p className="chat__status" role="status" data-testid="chat-model-note">
          {t("assist.modelFallback", {
            requested: modelNote.requested,
            model: modelLabel(modelNote.model),
          })}
        </p>
      )}

      {chat.failure !== null && (
        <ErrorBar
          testId="chat-error"
          message={failureText(chat)}
          log={failureHasLog(chat.failure)}
          {...(chat.failure !== "chat_send_failed"
            ? { actionLabel: t("dashboard.chatRetry"), onAction: startChat }
            : unsent !== null
              ? {
                  actionLabel: t("dashboard.chatResend"),
                  onAction: () => {
                    sendChat(unsent.text, unsent.key);
                  },
                }
              : {})}
        />
      )}

      {showIdle ? (
        <div className="chat__idle">
          <Notice
            testId="chat-idle"
            title={t("dashboard.chatIdleTitle")}
            text={t("dashboard.chatIdleText")}
            action={{ label: t("dashboard.chatStart"), onClick: startChat, testId: "chat-start" }}
          />
          <button
            type="button"
            className="chat__idle-doctor"
            onClick={doctor}
            data-testid="chat-idle-doctor"
          >
            <Icon name="health" />
            {t("doctor.idleAction")}
          </button>
        </div>
      ) : (
        <>
          <ol
            ref={log}
            className="chat__log"
            // A live list, not role="log": that role on <ol> drops the list its entries need.
            aria-live="polite"
            aria-label={t("dashboard.chatLog")}
            aria-busy={chat.phase === "busy"}
            tabIndex={0}
            data-testid="chat-log"
          >
            {chat.entries.length === 0 && (
              <Welcome ready={chat.phase === "ready"} onDoctor={doctor} />
            )}
            {chat.entries.map((entry) => (
              <Entry
                key={entry.key}
                entry={entry}
                proposals={chat.proposals}
                onRecheck={recheck}
                ready={chat.phase === "ready"}
                latestTurn={entry === latestTurnEntry}
              />
            ))}
            {chat.phase === "busy" && (
              <li className="chat__typing" data-testid="chat-typing">
                <span className="chat__dots" aria-hidden="true">
                  <span />
                  <span />
                  <span />
                </span>
                <span className="visually-hidden">{t("dashboard.chatStatusBusy")}</span>
              </li>
            )}
          </ol>
          <ChatComposer
            draft={draft}
            onDraft={keepChatDraft}
            running={running}
            sendable={sendable}
            inputRef={input}
            onDoctor={doctor}
          />
        </>
      )}
    </section>
  );
}
