// AI Assist (#338): typed access to the agent chat of the Rust core. The chat is about one
// question card; the AI only drafts an answer, the human sends it. Needs the one-time consent
// (`AiConfig.agent_consent`) and is unavailable in the store build.

import { invoke, listen } from "../platform/platform";
import type { Question } from "../question/types";
import { AGENTS } from "./aiModels";
import type { AgentSpendReply } from "./apiBudget";
import { reportInvokeError } from "./log";
import type { AgentKind, AgentModels, ChatEvent, ModelFallback } from "./types";

/** Event carrying one `ChatEvent` of the agent chat. */
const AGENT_CHAT_EVENT = "agent-chat-event";

/** The agent picked for the question card's chat (`ai.agents.drafting`) and whether it can run. */
export type AgentStatus =
  | { readonly state: "available"; readonly kind: AgentKind; readonly version: string | null }
  | { readonly state: "not_installed"; readonly kind: AgentKind }
  | { readonly state: "not_logged_in"; readonly kind: AgentKind }
  | { readonly state: "unavailable_in_store" };

/** `AgentRow` in crates/core/src/agent/acp/detect.rs: one agent of the settings list (#425). */
export interface AgentRow {
  readonly kind: AgentKind;
  readonly state: "ready" | "not_installed" | "not_logged_in";
  readonly version: string | null;
  /** The install command (not installed) or the login command (not logged in). */
  readonly fix: string | null;
  /**
   * A state the UI words on its own (`RowNotice`): Gemini CLI signed in with a Google account,
   * which Google no longer serves; absent while there is none and from older cores.
   */
  readonly notice?: "subscription_ended";
}

/** Every chat agent with its state; `store_build` = no agent can run in this build. */
export interface AgentList {
  readonly store_build: boolean;
  readonly agents: readonly AgentRow[];
  /** The headless program of each agent that the orchestrator workers start (#442). */
  readonly workers: readonly AgentRow[];
}

export interface AgentChatArgs {
  /** `owner/name` of the repository. */
  readonly repo: string;
  readonly issue_number: number;
  readonly issue_title: string;
  readonly question: Question;
  /** Language the AI answers in (a name such as "German"); omitted = the human's language. */
  readonly language?: string | null;
}

/** An answer draft found in an AI message; the human reviews and sends it. */
export interface AnswerDraft {
  /** Answer line of docs/question-format.md, e.g. `1b` or `2 yes`. */
  readonly answer_line: string;
  /** Free text after the answer line; empty when there is none. */
  readonly free_text: string;
}

/** `CmdError.reason` values of the agent commands. */
export type AgentErrorReason =
  | "store_build"
  | "consent_missing"
  | "not_installed"
  | "not_logged_in"
  | "start_failed"
  | "not_running"
  | "send_failed";

/** The reason of a refused agent command, or null for any other error. */
export function agentErrorReason(err: unknown): AgentErrorReason | null {
  if (typeof err !== "object" || err === null) return null;
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "agent" || typeof reason !== "string") return null;
  return reason as AgentErrorReason;
}

/**
 * What the error of a chat whose agent cannot start names (#338): the agent, the program it tried
 * to start (a start that failed) and the command that fixes it (not installed, not signed in,
 * adapter missing).
 */
export interface AgentFailureDetail {
  readonly agent: AgentKind;
  readonly program: string | null;
  readonly fix: string | null;
}

/** The agent details of a refused chat command, or null when it names no agent. */
export function agentFailureDetail(err: unknown): AgentFailureDetail | null {
  if (typeof err !== "object" || err === null) return null;
  const { agent, program, fix } = err as { agent?: unknown; program?: unknown; fix?: unknown };
  const kind = AGENTS.find((k) => k === agent);
  if (kind === undefined) return null;
  return {
    agent: kind,
    program: typeof program === "string" && program !== "" ? program : null,
    fix: typeof fix === "string" && fix !== "" ? fix : null,
  };
}

async function call<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/** Whether the agent CLI can be used (never starts a chat). */
export function agentStatus(): Promise<AgentStatus> {
  return call<AgentStatus>("agent_status");
}

/** Every chat agent with its state, for the settings (never starts a chat). */
export function agentList(): Promise<AgentList> {
  return call<AgentList>("agent_list");
}

/**
 * Every agent's models for the settings: Codex's as its installed CLI lists them (read at most
 * daily or after a CLI update), the others' aliases (`agent_models`).
 */
export function agentModels(): Promise<readonly AgentModels[]> {
  return call<readonly AgentModels[]>("agent_models");
}

/**
 * The runs the dispatcher recorded since `since` (epoch ms) with their tokens, and each agent's
 * billing as its login tells (#1713). Never asks the network.
 */
export function agentSpend(since: number): Promise<AgentSpendReply> {
  return call<AgentSpendReply>("agent_spend", { since });
}

/** Starts the chat for one question, replacing a running one; the context is sent first. */
export function agentChatStart(args: AgentChatArgs): Promise<ModelFallback | null> {
  return call<ModelFallback | null>("agent_chat_start", { args });
}

/** Sends one user message to the running chat. */
export function agentChatSend(text: string): Promise<void> {
  return call("agent_chat_send", { text });
}

/** Stops the chat; a no-op when none runs. */
export function agentChatStop(): Promise<void> {
  return call("agent_chat_stop");
}

/** The last complete answer draft in an AI message, or null (parsed in the core). */
export function agentParseDraft(text: string): Promise<AnswerDraft | null> {
  return call<AnswerDraft | null>("agent_parse_draft", { text });
}

/** Subscribes to the chat events; returns the unsubscribe function. */
export function onAgentChatEvent(handler: (event: ChatEvent) => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  void listen<ChatEvent>(AGENT_CHAT_EVENT, handler).then((fn) => {
    if (cancelled) fn();
    else unlisten = fn;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}
