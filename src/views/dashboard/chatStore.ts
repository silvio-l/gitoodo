// The orchestrator chat outlives its view (#309): the session runs in the core, so the
// conversation is kept here and follows the events even while another view shows.

import { useSyncExternalStore } from "react";
import {
  orchestratorChatProposal,
  orchestratorChatProposalApply,
  orchestratorChatProposalDiscard,
  orchestratorChatSend,
  orchestratorChatStart,
  orchestratorChatStop,
  subscribe,
} from "../../core/api";
import {
  CHAT_INITIAL,
  chatFailure,
  isProposal,
  proposalFailure,
  reduceChat,
  isRunning,
  resumeId,
  SCOPE_ALL,
  scopeKey,
  type ChatAction,
  type ChatState,
} from "./chat";
import { agentFailureDetail } from "../../core/agent";
import type { ChatEvent, ChatScope, ModelFallback } from "../../core/types";
import { track } from "../../core/usage";
import { announceRepoPoll } from "../../state/repoWork";
import { readDoctor, type DoctorSync } from "./doctorRun";

let state: ChatState = CHAT_INITIAL;
/** What the chat looks at (#339); it applies from the next start. */
let scope: ChatScope = SCOPE_ALL;
let following = false;
const listeners = new Set<() => void>();

function notify(): void {
  listeners.forEach((listener) => {
    listener();
  });
}

function dispatch(action: ChatAction): void {
  const next = reduceChat(state, action);
  if (next === state) return;
  state = next;
  notify();
}

/** Loads the card of proposal `id` from the core; reads only, never writes. */
function loadProposal(id: string): void {
  orchestratorChatProposal(id).then(
    (view) => {
      dispatch({ type: "local_proposal", view });
    },
    (err: unknown) => {
      dispatch({ type: "local_proposal_failed", id, failure: proposalFailure(err) });
    },
  );
}

/** A session event; a proposal the MCP server accepted gets its card (#340). */
function onEvent(event: ChatEvent): void {
  dispatch(event);
  if (event.type !== "tool_result" || event.is_error) return;
  const entry = state.entries.find((e) => e.kind === "tool" && e.toolId === event.id);
  if (entry !== undefined && isProposal(entry) && !(event.id in state.proposals)) {
    loadProposal(event.id);
  }
}

/** Subscribes to the session's events once, on first use; the chat lives as long as the app. */
function follow(): void {
  if (following) return;
  following = true;
  subscribe("orchestrator-chat-event", onEvent);
}

function listen(listener: () => void): () => void {
  follow();
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function read(): ChatState {
  return state;
}

export function useChat(): ChatState {
  return useSyncExternalStore(listen, read);
}

function readScope(): ChatScope {
  return scope;
}

export function useChatScope(): ChatScope {
  return useSyncExternalStore(listen, readScope);
}

/** Set when the chosen model was unavailable and the recommended one runs instead (#341). */
let modelNote: ModelFallback | null = null;

function setModelNote(next: ModelFallback | null): void {
  modelNote = next;
  notify();
}

function readModelNote(): ModelFallback | null {
  return modelNote;
}

export function useChatModelNote(): ModelFallback | null {
  return useSyncExternalStore(listen, readModelNote);
}

/**
 * Narrows (or widens) what the chat looks at. A running session restarts with the new scope and
 * keeps its conversation; a stopped one picks the scope up on its next start.
 */
export function setChatScope(next: ChatScope): void {
  if (scopeKey(next) === scopeKey(scope)) return;
  scope = next;
  notify();
  if (isRunning(state)) startChat();
}

/** "Discuss in chat" from the overview: this scope, and the session running. */
export function discussInChat(next: ChatScope): void {
  setChatScope(next);
  if (!isRunning(state)) startChat();
}

/** Starts the session; after an end it continues the last conversation. */
export function startChat(): void {
  follow();
  const resume = resumeId(state);
  dispatch({ type: "local_start" });
  setModelNote(null);
  orchestratorChatStart(resume, scope).then(
    (fallback) => {
      setModelNote(fallback);
      dispatch({ type: "local_started" });
    },
    (err: unknown) => {
      dispatch({ type: "local_failed", failure: chatFailure(err), agent: agentFailureDetail(err) });
    },
  );
}

let draft = "";
/** The draft a failed send put back, and the entry it belongs to (#1303). */
let restored: { readonly key: number; readonly text: string } | null = null;

function setDraft(text: string): void {
  if (text === draft) return;
  draft = text;
  notify();
}

/** The unsent message; it waits here while another tab shows (#379). */
export function chatDraft(): string {
  return draft;
}

export function useChatDraft(): string {
  return useSyncExternalStore(listen, chatDraft);
}

export function keepChatDraft(text: string): void {
  setDraft(text);
}

/** Whether user entry `key` is still marked as not sent. */
function isUnsent(key: number): boolean {
  return state.entries.some((e) => e.kind === "user" && e.key === key && e.unsent === true);
}

/**
 * Sends `text`; with `key` the unsent message of that entry again (#1218). `typed` is what the
 * user wrote (before references and commands were expanded): a failed send puts it back into
 * an empty composer (#1303). Sending that restored draft unchanged resends its entry in place,
 * and resending the entry takes the restored draft out of the composer, so the message shows once.
 */
export function sendChat(text: string, key?: number, typed: string = text): void {
  const pending = restored;
  restored = null;
  let at = key;
  if (at === undefined && pending !== null && pending.text === typed && isUnsent(pending.key)) {
    at = pending.key;
  }
  if (at !== undefined && pending?.key === at && draft === pending.text) setDraft("");
  const target = at ?? state.nextKey;
  const original = pending !== null && pending.key === at ? pending.text : typed;
  dispatch(at === undefined ? { type: "local_send", text } : { type: "local_send", text, key: at });
  orchestratorChatSend(text).catch((err: unknown) => {
    // A command that broke on the way (no reason from the core) did not send either.
    const failure = chatFailure(err);
    dispatch({
      type: "local_failed",
      failure: failure === "unknown" ? "chat_send_failed" : failure,
    });
    if (!isUnsent(target) || draft.trim() !== "") return;
    restored = { key: target, text: original };
    setDraft(original);
  });
}

/** The last message the session did not get, while it can go again; else null. */
export function unsentMessage(chat: ChatState): { key: number; text: string } | null {
  if (chat.phase !== "ready") return null;
  const entry = chat.entries.findLast((e) => e.kind === "user" && e.unsent === true);
  return entry?.kind === "user" ? { key: entry.key, text: entry.text } : null;
}

/** Stops the session; the `ended` event follows from the core. */
export function stopChat(): void {
  orchestratorChatStop().catch(() => undefined);
}

/**
 * `/doctor` (system check): runs in the app, not in the session, so it also works while the chat
 * is stopped. A new checklist entry, or entry `key` checked again in place.
 */
export function runDoctor(sources: DoctorSync, key?: number): void {
  const at = key ?? state.nextKey;
  dispatch(
    key === undefined ? { type: "local_doctor_start" } : { type: "local_doctor_start", key },
  );
  void readDoctor(sources).then((report) => {
    track({ type: "doctor_result", state: report.overall });
    dispatch({ type: "local_doctor_done", key: at, report });
  });
}

/** Forgets the conversation; the next start begins a new session. */
export function clearChat(): void {
  dispatch({ type: "local_clear" });
}

/** A refused OK or discard; one that came too late reloads the card to show what happened. */
function refused(id: string, err: unknown): void {
  const failure = proposalFailure(err);
  dispatch({ type: "local_proposal_failed", id, failure });
  if (failure === "proposal_settled") loadProposal(id);
}

/** The human's OK for proposal `id`: the core applies it at most once. */
export function applyProposal(id: string): void {
  dispatch({ type: "local_proposal_busy", id });
  orchestratorChatProposalApply(id).then(
    (next) => {
      dispatch({ type: "local_proposal_state", id, state: next });
      // A repository the OK created and switched on shows in the sidebar at once (#1654).
      if (next.phase === "applied") {
        announceRepoPoll();
        if (state.proposals[id]?.view?.proposal.change.kind === "create_repo") loadProposal(id);
      }
    },
    (err: unknown) => {
      refused(id, err);
    },
  );
}

/** Discards proposal `id`; nothing is written. */
export function discardProposal(id: string): void {
  dispatch({ type: "local_proposal_busy", id });
  orchestratorChatProposalDiscard(id).then(
    () => {
      dispatch({ type: "local_proposal_state", id, state: { phase: "discarded" } });
    },
    (err: unknown) => {
      refused(id, err);
    },
  );
}

/** Reads proposal `id` again, e.g. after its preview could not be loaded. */
export function reloadProposal(id: string): void {
  dispatch({ type: "local_proposal_busy", id });
  loadProposal(id);
}
