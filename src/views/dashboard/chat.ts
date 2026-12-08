// Orchestrator chat (#309): turns the session's events and the user's own actions into the
// conversation the chat view shows. Pure, so the mapping is tested without the UI.

import type {
  ChatEvent,
  ChatScope,
  ProposalSide,
  ProposalState,
  ProposalView,
} from "../../core/types";
import type { AgentFailureDetail } from "../../core/agent";
import type { DoctorReport } from "./doctor";

/** Why a chat command failed; anything unexpected counts as `unknown`. */
export type ChatFailure =
  | "cli_missing"
  | "agent_not_installed"
  | "agent_not_logged_in"
  | "chat_start_failed"
  | "chat_not_running"
  | "chat_send_failed"
  | "unknown";

/**
 * `idle`: never started; `starting`: waiting for the session; `ready`: may send; `busy`: a turn
 * runs; `ended`: the process is gone; `failed`: the start failed.
 */
export type ChatPhase = "idle" | "starting" | "ready" | "busy" | "ended" | "failed";

interface ToolOutcome {
  readonly text: string;
  readonly isError: boolean;
}

export type ChatEntry =
  | {
      readonly kind: "user";
      readonly key: number;
      readonly text: string;
      /** The core refused to pass it to the session (#1218): it can be sent again. */
      readonly unsent?: true;
    }
  | { readonly kind: "assistant"; readonly key: number; readonly text: string }
  | {
      readonly kind: "tool";
      readonly key: number;
      readonly toolId: string;
      /** Tool name without the `mcp__gitoodo__` prefix. */
      readonly name: string;
      /** One line of the arguments, `key: value, …`; shown only on demand (#1302). */
      readonly args: string;
      /** The repository or item the call reads or changes, readable (`o/r #12`); `null`: none. */
      readonly target: string | null;
      /** `null` while the tool runs. */
      readonly outcome: ToolOutcome | null;
    }
  | { readonly kind: "empty_reply" | "turn_limit"; readonly key: number }
  /** A turn that ended with an error; `text` is the session's description. */
  | { readonly kind: "turn_error"; readonly key: number; readonly text: string }
  /** A system check (`/doctor`) run in the app; `report` is `null` while it runs. */
  | { readonly kind: "doctor"; readonly key: number; readonly report: DoctorReport | null };

/** Why loading, applying or discarding a proposal failed (#340). */
export type ProposalFailure = "proposal_unknown" | "proposal_settled" | "unknown";

/** A forge change proposed in the chat, as its card knows it; keyed by the tool call id. */
export interface ProposalCard {
  /** `null` until the core answered. */
  readonly view: ProposalView | null;
  /** An OK or a discard is on its way. */
  readonly busy: boolean;
  readonly failure: ProposalFailure | null;
}

export interface ChatState {
  readonly phase: ChatPhase;
  /** Claude session id; a restart resumes it. */
  readonly sessionId: string | null;
  readonly model: string | null;
  readonly entries: readonly ChatEntry[];
  /** Last failed command, shown until the next action. */
  readonly failure: ChatFailure | null;
  /** What that failure names about the agent (#338): which one, its program and the fix. */
  readonly failureAgent: AgentFailureDetail | null;
  /** Exit code once the process ended. */
  readonly exitCode: number | null;
  /** A sent message still has no visible response in this turn. */
  readonly awaitingOutput: boolean;
  readonly nextKey: number;
  /** Proposed forge changes by tool call id (#340). */
  readonly proposals: Readonly<Record<string, ProposalCard>>;
}

/** The session's events plus what the user did (`local_*`). */
export type ChatAction =
  | ChatEvent
  | { readonly type: "local_start" }
  /** The start command returned: the process runs (its `started` event follows the first turn). */
  | { readonly type: "local_started" }
  /** `key`: the unsent message sent again in place, no new entry. */
  | { readonly type: "local_send"; readonly text: string; readonly key?: number }
  | {
      readonly type: "local_failed";
      readonly failure: ChatFailure;
      readonly agent?: AgentFailureDetail | null;
    }
  | { readonly type: "local_clear" }
  /** `/doctor`: a new checklist entry, or `key` checks again in place. */
  | { readonly type: "local_doctor_start"; readonly key?: number }
  | { readonly type: "local_doctor_done"; readonly key: number; readonly report: DoctorReport }
  /** The core's view of a proposal (loaded, or reloaded after a refusal). */
  | { readonly type: "local_proposal"; readonly view: ProposalView }
  | { readonly type: "local_proposal_busy"; readonly id: string }
  /** The outcome of an OK or a discard. */
  | { readonly type: "local_proposal_state"; readonly id: string; readonly state: ProposalState }
  | {
      readonly type: "local_proposal_failed";
      readonly id: string;
      readonly failure: ProposalFailure;
    };

export const CHAT_INITIAL: ChatState = {
  phase: "idle",
  sessionId: null,
  model: null,
  entries: [],
  failure: null,
  failureAgent: null,
  exitCode: null,
  awaitingOutput: false,
  nextKey: 0,
  proposals: {},
};

const FAILURES: readonly ChatFailure[] = [
  "cli_missing",
  "agent_not_installed",
  "agent_not_logged_in",
  "chat_start_failed",
  "chat_not_running",
  "chat_send_failed",
];

/** The failure reason of a rejected chat command. */
export function chatFailure(err: unknown): ChatFailure {
  if (typeof err !== "object" || err === null) return "unknown";
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "orchestrator") return "unknown";
  return FAILURES.find((f) => f === reason) ?? "unknown";
}

const PROPOSAL_FAILURES: readonly ProposalFailure[] = ["proposal_unknown", "proposal_settled"];

/** The failure reason of a rejected proposal command. */
export function proposalFailure(err: unknown): ProposalFailure {
  if (typeof err !== "object" || err === null) return "unknown";
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "orchestrator") return "unknown";
  return PROPOSAL_FAILURES.find((f) => f === reason) ?? "unknown";
}

/** The tool through which the chat proposes a forge change; it writes nothing itself. */
const PROPOSE_TOOL = "forge_propose_change";

/**
 * The tool call whose proposal a card shows: a proposal the MCP server accepted. A refused call
 * (error result) proposed nothing, and a running one has nothing to show yet.
 */
export function isProposal(entry: ChatEntry): boolean {
  return (
    entry.kind === "tool" &&
    entry.name === PROPOSE_TOOL &&
    entry.outcome !== null &&
    !entry.outcome.isError
  );
}

/** Labels a change adds and removes, from the item's labels before and after it. */
export function labelDiff(
  before: ProposalSide | null,
  after: ProposalSide | null,
): { readonly added: readonly string[]; readonly removed: readonly string[] } {
  const was = before?.labels ?? [];
  const will = after?.labels ?? was;
  return {
    added: will.filter((label) => !was.includes(label)),
    removed: was.filter((label) => !will.includes(label)),
  };
}

function withCard(
  state: ChatState,
  id: string,
  update: (card: ProposalCard) => ProposalCard,
): ChatState {
  const card = state.proposals[id] ?? { view: null, busy: false, failure: null };
  return { ...state, proposals: { ...state.proposals, [id]: update(card) } };
}

const TOOL_PREFIX = "mcp__gitoodo__";

/** `mcp__gitoodo__ledger_list_items` → `ledger_list_items`; other tools keep their name. */
export function toolName(name: string): string {
  return name.startsWith(TOOL_PREFIX) ? name.slice(TOOL_PREFIX.length) : name;
}

function valueText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value === null || value === undefined) return "null";
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return JSON.stringify(value);
}

/** One line of a tool call's arguments, whole: the row shows them only on demand (#1302). */
export function toolArgs(input: unknown): string {
  let text: string;
  if (input === null || input === undefined) text = "";
  else if (typeof input === "object" && !Array.isArray(input)) {
    text = Object.entries(input as Record<string, unknown>)
      .map(([key, value]) => `${key}: ${valueText(value)}`)
      .join(", ");
  } else text = valueText(input);
  return text.replace(/\s+/g, " ").trim();
}

/** An item key `account/owner/repo#12`: the repository and the number. */
const ITEM_KEY = /^[^/]+\/([^/]+\/[^/#]+)#(\d+)$/;

/**
 * What a tool call is about, in the form the chat shows a scope (`o/r`, `o/r #12`): the item of
 * its `key`, else its `repo`. Other arguments (filters, texts) stay in the details (#1302).
 */
export function toolTarget(input: unknown): string | null {
  if (typeof input !== "object" || input === null || Array.isArray(input)) return null;
  const { key, repo } = input as { key?: unknown; repo?: unknown };
  if (typeof key === "string") {
    const item = ITEM_KEY.exec(key);
    if (item !== null) return `${item[1] ?? ""} #${item[2] ?? ""}`;
  }
  return typeof repo === "string" && repo.trim() !== "" ? repo.trim() : null;
}

/** An entry before it gets its key. */
type NewEntry = ChatEntry extends infer E ? (E extends ChatEntry ? Omit<E, "key"> : never) : never;

function push(state: ChatState, entry: NewEntry): Pick<ChatState, "entries" | "nextKey"> {
  return {
    entries: [...state.entries, { ...entry, key: state.nextKey }],
    nextKey: state.nextKey + 1,
  };
}

/** Marks user entry `key` as not sent, or as sent again. */
function withUnsent(entries: readonly ChatEntry[], key: number, unsent: boolean): ChatEntry[] {
  return entries.map((entry) => {
    if (entry.kind !== "user" || entry.key !== key) return entry;
    if (unsent) return { ...entry, unsent: true };
    return { kind: "user", key: entry.key, text: entry.text };
  });
}

/** Sets the report of doctor entry `key`; any other key changes nothing. */
function withDoctor(state: ChatState, key: number, report: DoctorReport | null): ChatState {
  if (!state.entries.some((e) => e.kind === "doctor" && e.key === key)) return state;
  const entries = state.entries.map((entry) =>
    entry.kind === "doctor" && entry.key === key ? { ...entry, report } : entry,
  );
  return { ...state, entries };
}

/** Whether the log holds anything of the session itself, not only local system checks. */
export function hasConversation(entries: readonly ChatEntry[]): boolean {
  return entries.some((e) => e.kind !== "doctor");
}

/** The next state after `action`; unknown and malformed events change nothing. */
export function reduceChat(state: ChatState, action: ChatAction): ChatState {
  switch (action.type) {
    case "local_start":
      return { ...state, phase: "starting", failure: null, failureAgent: null, exitCode: null };
    case "local_started":
      return state.phase === "starting" ? { ...state, phase: "ready" } : state;
    case "local_send":
      return {
        ...state,
        ...(action.key === undefined
          ? push(state, { kind: "user", text: action.text })
          : { entries: withUnsent(state.entries, action.key, false) }),
        phase: "busy",
        awaitingOutput: true,
        failure: null,
        failureAgent: null,
      };
    case "local_failed": {
      const phase: ChatPhase =
        action.failure === "chat_not_running"
          ? "ended"
          : state.phase === "starting"
            ? "failed"
            : state.phase === "busy"
              ? "ready"
              : state.phase;
      // The message that did not reach the session says so and can be sent again (#1218).
      const sent = state.entries.findLast((entry) => entry.kind === "user");
      const entries =
        action.failure === "chat_send_failed" && state.phase === "busy" && sent !== undefined
          ? withUnsent(state.entries, sent.key, true)
          : state.entries;
      return {
        ...state,
        entries,
        phase,
        failure: action.failure,
        failureAgent: action.agent ?? null,
      };
    }
    case "local_clear":
      return { ...CHAT_INITIAL, phase: state.phase === "busy" ? "ready" : state.phase };
    case "local_doctor_start":
      if (action.key === undefined) {
        return { ...state, ...push(state, { kind: "doctor", report: null }) };
      }
      return withDoctor(state, action.key, null);
    case "local_doctor_done":
      return withDoctor(state, action.key, action.report);
    case "local_proposal":
      return withCard(state, action.view.id, () => ({
        view: action.view,
        busy: false,
        failure: null,
      }));
    case "local_proposal_busy":
      return withCard(state, action.id, (card) => ({ ...card, busy: true, failure: null }));
    case "local_proposal_state":
      return withCard(state, action.id, (card) => ({
        view: card.view === null ? null : { ...card.view, state: action.state },
        busy: false,
        failure: null,
      }));
    case "local_proposal_failed":
      return withCard(state, action.id, (card) => ({
        ...card,
        busy: false,
        failure: action.failure,
      }));
    case "started":
      return {
        ...state,
        phase: state.phase === "busy" ? "busy" : "ready",
        sessionId: action.session_id === "" ? state.sessionId : action.session_id,
        model: action.model,
      };
    case "text": {
      if (action.text.trim() === "") return state;
      const last = state.entries.at(-1);
      if (last?.kind === "assistant") {
        const merged = { ...last, text: `${last.text}\n\n${action.text}` };
        return {
          ...state,
          awaitingOutput: false,
          entries: [...state.entries.slice(0, -1), merged],
        };
      }
      return {
        ...state,
        awaitingOutput: false,
        ...push(state, { kind: "assistant", text: action.text }),
      };
    }
    case "tool_use":
      return {
        ...state,
        awaitingOutput: false,
        ...push(state, {
          kind: "tool",
          toolId: action.id,
          name: toolName(action.name),
          args: toolArgs(action.input),
          target: toolTarget(action.input),
          outcome: null,
        }),
      };
    case "tool_result": {
      const at = state.entries.findIndex((e) => e.kind === "tool" && e.toolId === action.id);
      if (at < 0) return state;
      const entries = state.entries.map((entry, i) =>
        i === at && entry.kind === "tool"
          ? { ...entry, outcome: { text: action.text, isError: action.is_error } }
          : entry,
      );
      return { ...state, entries };
    }
    case "turn_done": {
      const next: ChatState = {
        ...state,
        phase: state.phase === "ended" ? "ended" : "ready",
        awaitingOutput: false,
        sessionId: action.session_id ?? state.sessionId,
      };
      if (!action.is_error) {
        return state.phase === "busy" && state.awaitingOutput
          ? { ...next, ...push(next, { kind: "empty_reply" }) }
          : next;
      }
      if (action.result === "error_max_turns") {
        return { ...next, ...push(next, { kind: "turn_limit" }) };
      }
      return { ...next, ...push(next, { kind: "turn_error", text: action.result }) };
    }
    case "ended":
      return { ...state, phase: "ended", exitCode: action.code };
    case "other":
    case "malformed":
      return state;
  }
}

/** Whether the input may send now. */
export function canSend(state: ChatState, draft: string): boolean {
  return state.phase === "ready" && draft.trim() !== "";
}

/** Whether the session process runs (or is being started). */
export function isRunning(state: ChatState): boolean {
  return state.phase === "starting" || state.phase === "ready" || state.phase === "busy";
}

/** The session a restart continues: only when there is a conversation to continue. */
export function resumeId(state: ChatState): string | null {
  return hasConversation(state.entries) ? state.sessionId : null;
}

export const SCOPE_ALL: ChatScope = { kind: "all" };

/** A stable key of a scope, to compare two scopes. */
export function scopeKey(scope: ChatScope): string {
  switch (scope.kind) {
    case "all":
      return "all";
    case "repo":
      return `${scope.account}/${scope.repo}`;
    default:
      return `${scope.account}/${scope.repo}#${String(scope.number)}`;
  }
}

/** What the scope chip names: `owner/name` or `owner/name #7`; `null` for every repository. */
export function scopeTarget(scope: ChatScope): string | null {
  switch (scope.kind) {
    case "all":
      return null;
    case "repo":
      return scope.repo;
    default:
      return `${scope.repo} #${String(scope.number)}`;
  }
}

/** Key of the system check when it is the newest entry: its verdict sits at the block's top. */
export function lastDoctorKey(entries: readonly ChatEntry[]): number | null {
  const last = entries[entries.length - 1];
  return last?.kind === "doctor" ? last.key : null;
}

/** Where the log scrolls after a change: to a system check's head, else to the end (follow). */
export function logScrollTop(p: {
  readonly scrollTop: number;
  readonly scrollHeight: number;
  readonly headOffset: number | null;
}): number {
  return p.headOffset === null ? p.scrollHeight : p.scrollTop + p.headOffset;
}
