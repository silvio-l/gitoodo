// AI Assist on the question card (#338): pure state of the agent chat. The chat lives only in
// memory (never in the draft or anywhere else); the AI drafts, the human confirms and sends.

import type { AgentStatus } from "../../core/agent";
import type { ChatEvent, QuestionEntry } from "../../core/types";
import { parseAnswer } from "../../question/answer";
import type { AnswerValue, Question, QuestionBlock } from "../../question/types";

/** What the card offers: nothing yet, a hint instead of the chat, the consent step or the chat. */
export type AssistMode =
  "checking" | "store" | "not_installed" | "not_logged_in" | "consent_needed" | "ready";

export function assistMode(status: AgentStatus | null, consent: boolean): AssistMode {
  if (status === null) return "checking";
  if (status.state === "available") return consent ? "ready" : "consent_needed";
  if (status.state === "unavailable_in_store") return "store";
  return status.state;
}

interface ChatMessage {
  readonly role: "user" | "assistant";
  readonly text: string;
}

export interface ChatState {
  readonly messages: readonly ChatMessage[];
  /** The AI is working on a reply. */
  readonly streaming: boolean;
  /** The agent process ended; a new chat must be started. */
  readonly ended: boolean;
  /** The last turn ended with an error. */
  readonly failed: boolean;
}

/** A started chat: the context went out, the first reply is on its way. */
export const CHAT_STARTED: ChatState = {
  messages: [],
  streaming: true,
  ended: false,
  failed: false,
};

export type ChatAction =
  | { readonly type: "event"; readonly event: ChatEvent }
  | { readonly type: "user"; readonly text: string }
  | { readonly type: "send_failed" };

export function chatReducer(state: ChatState, action: ChatAction): ChatState {
  if (action.type === "user") {
    return {
      ...state,
      messages: [...state.messages, { role: "user", text: action.text }],
      streaming: true,
      failed: false,
    };
  }
  if (action.type === "send_failed") return { ...state, streaming: false, failed: true };
  const { event } = action;
  switch (event.type) {
    case "text": {
      const last = state.messages.at(-1);
      // Each text event is a whole block of the reply; blocks of one reply form one message.
      const messages =
        last?.role === "assistant" && state.streaming
          ? [
              ...state.messages.slice(0, -1),
              { role: last.role, text: `${last.text}\n\n${event.text}` },
            ]
          : [...state.messages, { role: "assistant" as const, text: event.text }];
      return { ...state, messages, streaming: true };
    }
    case "turn_done":
      return { ...state, streaming: false, failed: event.is_error };
    case "ended":
      return { ...state, streaming: false, ended: true };
    default:
      return state;
  }
}

/** The text of the last AI message, or "" if the AI has not replied yet. */
export function lastAssistantText(state: ChatState): string {
  for (let i = state.messages.length - 1; i >= 0; i -= 1) {
    const message = state.messages[i];
    if (message?.role === "assistant") return message.text;
  }
  return "";
}

const DRAFT_BLOCK_RE = /<!--\s*gitoodo:draft\s*-->[\s\S]*?<!--\s*\/gitoodo:draft\s*-->/g;
const DRAFT_OPEN_RE = /<!--\s*gitoodo:draft\s*-->[\s\S]*$/;

/** A message without its machine-readable draft blocks (also a half-written one), for display. */
export function stripDraft(text: string): string {
  return text.replace(DRAFT_BLOCK_RE, "").replace(DRAFT_OPEN_RE, "").trim();
}

/**
 * The value an answer line of the AI gives one question (`2b`, `3 yes`, `4 "text"`), read with
 * the same parser as answer comments; `undefined` if the line does not answer this question or
 * the value does not fit its kind.
 */
export function answerLineToValue(question: Question, line: string): AnswerValue | undefined {
  const parsed = parseAnswer(`<!-- gitoodo:answer v2 id="assist" -->\n${line.trim()}`);
  const value = parsed?.entries.find((entry) => entry.number === question.number)?.value;
  if (value === undefined) return undefined;
  switch (value.kind) {
    case "choice": {
      if (question.kind !== "single" && question.kind !== "multiple") return undefined;
      const known = new Set<string>(question.options.map((option) => option.key));
      return value.keys.every((key) => known.has(key)) ? value : undefined;
    }
    case "yesno":
      return question.kind === "yesno" ? value : undefined;
    case "text":
      return question.kind === "text" ? value : undefined;
    case "explain":
      return value;
    case "other":
      return question.kind === "single" || question.kind === "multiple" ? value : undefined;
  }
}

/**
 * The note sent with the answer: the user's own note plus, if wanted, the chat summaries folded
 * into one `<details>` block. `null` if nothing is left.
 */
export function composeExtra(
  extra: string,
  summaries: readonly string[],
  include: boolean,
  label: string,
): string | null {
  const own = extra.trim();
  const parts = include ? summaries.map((s) => s.trim()).filter((s) => s !== "") : [];
  const folded =
    parts.length === 0
      ? ""
      : `<details>\n<summary>${label}</summary>\n\n${parts.join("\n\n")}\n\n</details>`;
  const text = [own, folded].filter((s) => s !== "").join("\n\n");
  return text === "" ? null : text;
}

/** A free comment uses the existing text-answer draft protocol internally, never on the forge. */
export const FREE_COMMENT_NUMBER = 1;

export function assistQuestion(
  number: number,
  block: QuestionBlock | undefined,
  source: Pick<QuestionEntry, "body" | "comments">,
): Question | undefined {
  if (block !== undefined) return block.questions.find((question) => question.number === number);
  if (number !== FREE_COMMENT_NUMBER) return undefined;
  return {
    number,
    kind: "text",
    recommended: [],
    text: [
      "Help me draft a reply to this issue. The quoted text answer becomes my free comment.",
      source.body,
      ...source.comments.map((comment) => `${comment.author}:\n${comment.body}`),
    ].join("\n\n"),
  };
}

/** What the large chat view names in its head: the repository, the issue and the question. */
export interface ChatContext {
  readonly repo: string;
  readonly issue: string;
  /** The discussed question; `undefined` for a free comment (its context is the whole issue). */
  readonly question: Question | undefined;
}

export function chatContext(
  number: number | null,
  block: QuestionBlock | undefined,
  entry: Pick<QuestionEntry, "repo" | "number" | "title">,
): ChatContext | null {
  if (number === null) return null;
  const question =
    block === undefined ? undefined : block.questions.find((q) => q.number === number);
  if (block !== undefined && question === undefined) return null;
  return { repo: entry.repo, issue: `#${String(entry.number)} ${entry.title}`, question };
}
