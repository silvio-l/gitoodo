// Agent session per repository (#433): the user's own coding agent in the system terminal, primed
// with a short Gitoodo context. The core builds and starts it; the frontend only picks the folder.

import { invoke } from "../platform/platform";
import { reportInvokeError } from "./log";
import type { AgentKind, SessionPlace, SessionWorkspace, WorkerLive } from "./types";

/** `CmdError.reason` values of `agent_session_open`. */
export type SessionErrorReason =
  | "no_local_copy"
  | "agent_missing"
  | "no_terminal"
  | "worktree_failed"
  | "script_failed"
  | "spawn_failed"
  | "no_host"
  | "host_failed"
  | "release_missing"
  | "no_target_branch";

const REASONS: ReadonlySet<string> = new Set<SessionErrorReason>([
  "no_local_copy",
  "agent_missing",
  "no_terminal",
  "worktree_failed",
  "script_failed",
  "spawn_failed",
  "no_host",
  "host_failed",
  "release_missing",
  "no_target_branch",
]);

/** The reason of a refused session start, or null for any other error. */
export function sessionErrorReason(err: unknown): SessionErrorReason | null {
  if (typeof err !== "object" || err === null) return null;
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "agent" || typeof reason !== "string" || !REASONS.has(reason)) return null;
  return reason as SessionErrorReason;
}

async function call<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/**
 * Opens the session of `repo` in a new terminal window and remembers `workspace` for the repo;
 * `issue` focuses the session on one item (#518).
 */
export function agentSessionOpen(
  account: string,
  repo: string,
  workspace: SessionWorkspace,
  issue?: number,
  agent?: AgentKind,
): Promise<void> {
  return call("agent_session_open", {
    account,
    repo,
    workspace,
    issue: issue ?? null,
    agent: agent ?? null,
  });
}

/** The coding agents installed on this computer that can open a session. */
export function agentSessionAgents(): Promise<AgentKind[]> {
  return call<AgentKind[]>("agent_session_agents");
}

/** The built-in primer template, for "Reset" in the settings. */
export function agentSessionDefaultTemplate(): Promise<string> {
  return call<string>("agent_session_default_template");
}

/** The key of a repo in `ai.session.workspaces`. */
export function sessionKey(account: string, repo: string): string {
  return `${account}/${repo}`;
}

/** One agent in the start dialog (`AgentChoice` in src-tauri/src/own_session.rs). */
export interface AgentChoice {
  readonly kind: AgentKind;
  readonly installed: boolean;
  /** Installed and signed in on this computer; omitted by older cores (falls back to `installed`). */
  readonly ready?: boolean;
  /** How to install it, shown when no agent is ready. */
  readonly install: string;
}

/** What the start dialog offers (`SessionOptions` in src-tauri/src/own_session.rs). */
export interface SessionOptions {
  /** The session runs in the app (direct build); else in a window of the system terminal. */
  readonly in_app: boolean;
  readonly agents: readonly AgentChoice[];
}

/** One own session of a repository (#991, `OwnSessionView` in src-tauri/src/own_session.rs). */
export interface OwnSession {
  readonly id: string;
  /** The terminal key for `dispatcher_attach` (`own:<id>`). */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  /** `null` for a leftover worktree found without its record. */
  readonly agent: AgentKind | null;
  readonly workspace: SessionPlace;
  /** The new branch of a worktree session; the issue's branch of a solve session. */
  readonly branch: string | null;
  readonly issue: number | null;
  /** Epoch milliseconds. */
  readonly started_at: number;
  /** The agent ended; the tile keeps its last screen until it is closed. */
  readonly ended: boolean;
  /** The agent is gone and its worktree stays because it holds work: "Clean up…". */
  readonly kept: boolean;
  /** What a kept worktree holds. */
  readonly holds: Holds | null;
  /** A plain shell instead of an agent (#1645, or a release session in the terminal). */
  readonly terminal?: boolean;
  /** The release the session was opened for (#1146). */
  readonly release?: { readonly milestone: number; readonly title: string } | null;
  /**
   * An update replaced the program the session's host runs (macOS): its agent has no local
   * network any more, and the tile offers to reconnect it ([`ownSessionReconnect`]).
   */
  readonly network_lost?: boolean;
  /**
   * The session's host still runs, but the app lost its connection to it (its records folder was
   * deleted by hand, #2582): the tile shows it as disconnected and offers to reconnect it.
   */
  readonly detached?: boolean;
  /**
   * Bytes of build output Gitoodo removed from the session's worktree while it sat idle (git-ignored
   * folders only; the next build creates them again). Absent or null: nothing went.
   */
  readonly build_cleared?: number | null;
  /**
   * The repository was renamed on the forge and its folder keeps the old name while this session
   * runs in it; the folder follows once the session ends (#2527).
   */
  readonly holds_rename?: boolean;
}

/** What a kept session worktree holds; unknown facts (`known` false) count as work. */
interface Holds {
  readonly dirty: boolean;
  readonly commits: number;
  readonly known: boolean;
  /** The branch the worktree is on now when its agent switched away from the session's branch. */
  readonly switched_to?: string | null;
  /** Git no longer knows the folder as a worktree; only untracked leftover files remain. */
  readonly leftover?: boolean;
}

/**
 * The answer to closing a session: `unsaved` means it stayed, the folder holds changes; `kept`
 * means it closed and its worktree stays with the cleanup choices.
 */
export interface CloseReply {
  readonly closed: boolean;
  readonly unsaved: boolean;
  readonly kept: boolean;
}

/** The choices of "Clean up…" for a kept session worktree. */
export type CleanupAction = "open" | "push" | "backup" | "discard";

/** The answer to a cleanup: `pushed` names the branch on the forge after a push or a backup. */
export interface CleanupReply {
  readonly removed: boolean;
  readonly pushed: string | null;
}

/** The agents for the start dialog and whether the session runs in the app. */
export function agentSessionOptions(): Promise<SessionOptions> {
  return call<SessionOptions>("agent_session_options");
}

/** The own sessions of `repo`, oldest first. */
export function ownSessionList(account: string, repo: string): Promise<OwnSession[]> {
  return call<OwnSession[]>("own_session_list", { account, repo });
}

/** What one running own session's agent does now (`OwnSessionLive` in src-tauri/src/own_session.rs). */
export interface OwnSessionLive {
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
  /** From its terminal's status sequence or window title (`LiveState` in crates/core/src/agent/live.rs). */
  readonly state: WorkerLive["state"];
}

/**
 * What the agents of all running own sessions do now, over every repository, for the sidebar's
 * ring. Errors are not reported: the sidebar asks again later and shows no ring meanwhile.
 */
export function ownSessionLive(): Promise<OwnSessionLive[]> {
  return invoke<OwnSessionLive[]>("own_session_live");
}

/** Starts an own session of `repo` in the app and remembers the choices for the repo. */
export function ownSessionStart(
  account: string,
  repo: string,
  workspace: SessionWorkspace,
  agent: AgentKind,
  issue?: number,
): Promise<OwnSession> {
  return call<OwnSession>("own_session_start", {
    account,
    repo,
    workspace,
    issue: issue ?? null,
    agent,
  });
}

/**
 * "Solve with an agent" for a stalled issue: the person's own session in the issue's worktree
 * (its workers' folder and branch), opened with the issue, the stall and the last worker output.
 * A session for the issue that still runs comes back instead of a second one.
 */
export function stallSessionStart(
  account: string,
  repo: string,
  number: number,
  agent?: AgentKind,
): Promise<OwnSession> {
  return call<OwnSession>("stall_session_start", { account, repo, number, agent: agent ?? null });
}

/**
 * "Terminal (no agent)" (#1645): the person's own shell as one of their sessions of `repo`, in
 * the working copy or a fresh worktree; the same clean environment and redaction as an agent's.
 */
export function ownTerminalStart(
  account: string,
  repo: string,
  workspace: SessionWorkspace,
): Promise<OwnSession> {
  return call<OwnSession>("own_terminal_start", { account, repo, workspace });
}

/**
 * "Open terminal" on a question: a plain shell in the issue's worktree on its branch. `command`
 * stands in the prompt and is never sent by itself. A terminal of the issue that still runs comes
 * back instead of a second one.
 */
export function issueTerminalStart(
  account: string,
  repo: string,
  number: number,
  command?: string,
): Promise<OwnSession> {
  return call<OwnSession>("issue_terminal_start", {
    account,
    repo,
    number,
    command: command ?? null,
  });
}

/** Ends the own session `id`; without `confirmed` one with changes in its folder stays. */
export function ownSessionClose(id: string, confirmed: boolean): Promise<CloseReply> {
  return call<CloseReply>("own_session_close", { id, confirmed });
}

/**
 * Reconnects the own session `id` an update cut off from the local network: its agent starts
 * again under a new host in the same folder on the same branch, resuming its conversation where
 * the agent can. The answer is the new session, which takes the old one's place.
 */
export function ownSessionReconnect(id: string): Promise<OwnSession> {
  return call<OwnSession>("own_session_reconnect", { id });
}

/** Carries out a "Clean up…" choice for the kept session `id` ("discard" is confirmed first). */
export function ownSessionCleanup(id: string, action: CleanupAction): Promise<CleanupReply> {
  return call<CleanupReply>("own_session_cleanup", { id, action });
}
