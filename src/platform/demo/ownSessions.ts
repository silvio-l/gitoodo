// Demo own sessions (#991): the person's sessions the browser demo starts and closes, kept for the
// page's lifetime. Their terminals come from `demoAttach` (an agent waiting for a message). No
// process, no network.

import type { AgentKind, SessionWorkspace } from "../../core/types";
import type {
  CleanupAction,
  CleanupReply,
  CloseReply,
  OwnSession,
  OwnSessionLive,
  SessionOptions,
} from "../../core/agentSession";

const sessions: OwnSession[] = [];
let count = 0;

/** What the demo's start dialog offers: matches `demoWorkerRows` (three ready, three unready). */
export function demoSessionOptions(): SessionOptions {
  return {
    in_app: true,
    agents: [
      {
        kind: "claude_code",
        installed: true,
        ready: true,
        install: "npm install -g @anthropic-ai/claude-code",
      },
      { kind: "codex", installed: true, ready: true, install: "npm install -g @openai/codex" },
      {
        kind: "antigravity",
        installed: true,
        ready: true,
        install: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
      },
      {
        kind: "gemini",
        installed: true,
        ready: false,
        install: "npm install -g @google/gemini-cli",
      },
      {
        kind: "opencode",
        installed: true,
        ready: false,
        install: "npm install -g @opencode/cli",
      },
      {
        kind: "pi",
        installed: false,
        ready: false,
        install: "npm install -g @earendil-works/pi-coding-agent",
      },
    ],
  };
}

export function demoOwnSessionList(account: string, repo: string): OwnSession[] {
  return sessions.filter((s) => s.account === account && s.repo === repo);
}

/**
 * What the demo's running agent sessions do: they work on their turn, so the sidebar turns their
 * repository's ring (a plain shell and an ended or kept session show nothing).
 */
export function demoOwnSessionLive(): OwnSessionLive[] {
  return sessions
    .filter((s) => !s.ended && !s.kept && s.agent !== null && s.terminal !== true)
    .map((s) => ({ account: s.account, repo: s.repo, state: "working" }));
}

function stamp(at: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${String(at.getUTCFullYear())}${two(at.getUTCMonth() + 1)}${two(at.getUTCDate())}-${two(at.getUTCHours())}${two(at.getUTCMinutes())}${two(at.getUTCSeconds())}`;
}

export function demoOwnSessionStart(
  account: string,
  repo: string,
  workspace: SessionWorkspace,
  agent: AgentKind,
  issue: number | null,
): OwnSession {
  count += 1;
  const id = `w-${(0xa1b2c3000000 + count).toString(16)}`;
  const now = Date.now();
  const session: OwnSession = {
    id,
    key: `own:${id}`,
    account,
    repo,
    agent,
    workspace,
    branch: workspace === "worktree" ? `agent-session/${stamp(new Date(now))}` : null,
    issue,
    started_at: now,
    ended: false,
    kept: false,
    holds: null,
  };
  sessions.push(session);
  return session;
}

/**
 * "Solve with an agent" in the demo: a session in the issue's worktree on its workers' branch; a
 * running one for the same issue comes back instead of a second.
 */
export function demoStallSessionStart(account: string, repo: string, number: number): OwnSession {
  const running = sessions.find(
    (s) =>
      s.account === account &&
      s.repo === repo &&
      s.workspace === "issue" &&
      s.issue === number &&
      !s.ended,
  );
  if (running !== undefined) return running;
  count += 1;
  const id = `w-${(0xa1b2c3000000 + count).toString(16)}`;
  const session: OwnSession = {
    id,
    key: `own:${id}`,
    account,
    repo,
    agent: "claude_code",
    workspace: "issue",
    branch: `gitoodo/${String(number)}-fix`,
    issue: number,
    started_at: Date.now(),
    ended: false,
    kept: false,
    holds: null,
  };
  sessions.push(session);
  return session;
}

/**
 * The demo's working copy holds changes, so closing it asks first. A worktree session closes
 * without asking and stays kept, as if the agent had committed work no remote branch has yet:
 * the list then shows "Clean up…".
 */
export function demoOwnSessionClose(id: string, confirmed: boolean): CloseReply {
  const at = sessions.findIndex((s) => s.id === id);
  const session = sessions[at];
  if (session === undefined) return { closed: true, unsaved: false, kept: false };
  if (!confirmed && session.workspace === "local_copy") {
    return { closed: false, unsaved: true, kept: false };
  }
  if (session.workspace === "worktree") {
    sessions[at] = {
      ...session,
      ended: true,
      kept: true,
      holds: { dirty: true, commits: 2, known: true },
    };
    return { closed: true, unsaved: false, kept: true };
  }
  sessions.splice(at, 1);
  return { closed: true, unsaved: false, kept: false };
}

/**
 * "Reconnect session" in the demo: the session gets a new id, as under a new host, and keeps its
 * folder, branch and start.
 */
export function demoOwnSessionReconnect(id: string): OwnSession {
  const at = sessions.findIndex((s) => s.id === id);
  const session = sessions[at];
  if (session === undefined) throw new Error("session_gone");
  count += 1;
  const fresh = `w-${(0xa1b2c3000000 + count).toString(16)}`;
  const reconnected: OwnSession = {
    ...session,
    id: fresh,
    key: `own:${fresh}`,
    network_lost: false,
    detached: false,
  };
  sessions[at] = reconnected;
  return reconnected;
}

/** "Clean up…" in the demo: opening changes nothing, every other choice removes the worktree. */
export function demoOwnSessionCleanup(id: string, action: CleanupAction): CleanupReply {
  const at = sessions.findIndex((s) => s.id === id);
  const session = sessions[at];
  if (session === undefined || action === "open") return { removed: false, pushed: null };
  sessions.splice(at, 1);
  const branch = session.branch ?? "agent-session/demo";
  const rest = branch.replace(/^agent-session\//, "");
  // Like the app: a worktree its agent switched to another branch pushes that one.
  const pushed =
    action === "push"
      ? (session.holds?.switched_to ?? branch)
      : action === "backup"
        ? `gitoodo-backup/session-${rest}-${String(Math.floor(Date.now() / 1000))}`
        : null;
  return { removed: true, pushed };
}

/**
 * A release session in the demo (#1146): an agent or a plain terminal for one release; a running
 * one for the same release comes back instead of a second.
 */
export function demoReleaseSessionStart(
  account: string,
  repo: string,
  workspace: SessionWorkspace,
  agent: AgentKind | null,
  release: { readonly milestone: number; readonly title: string },
): OwnSession {
  const running = sessions.find(
    (s) =>
      s.account === account &&
      s.repo === repo &&
      !s.ended &&
      s.release?.milestone === release.milestone,
  );
  if (running !== undefined) return running;
  const started = demoOwnSessionStart(account, repo, workspace, agent ?? "claude_code", null);
  const session: OwnSession = { ...started, agent, terminal: agent === null, release };
  sessions[sessions.indexOf(started)] = session;
  return session;
}

/** "Terminal (no agent)" in the demo (#1645): a plain shell in the working copy or a worktree. */
export function demoOwnTerminalStart(
  account: string,
  repo: string,
  workspace: SessionWorkspace,
): OwnSession {
  count += 1;
  const id = `w-${(0xa1b2c3000000 + count).toString(16)}`;
  const now = Date.now();
  const session: OwnSession = {
    id,
    key: `own:${id}`,
    account,
    repo,
    agent: null,
    workspace,
    branch: workspace === "worktree" ? `agent-session/${stamp(new Date(now))}` : null,
    issue: null,
    started_at: now,
    ended: false,
    kept: false,
    holds: null,
    terminal: true,
  };
  sessions.push(session);
  return session;
}

/**
 * "Open terminal" on a question in the demo: a plain shell in the issue's worktree; a running one
 * for the same issue comes back instead of a second.
 */
export function demoIssueTerminalStart(account: string, repo: string, number: number): OwnSession {
  const running = sessions.find(
    (s) =>
      s.account === account &&
      s.repo === repo &&
      s.workspace === "issue" &&
      s.issue === number &&
      s.terminal === true &&
      !s.ended,
  );
  if (running !== undefined) return running;
  count += 1;
  const id = `w-${(0xa1b2c3000000 + count).toString(16)}`;
  const session: OwnSession = {
    id,
    key: `own:${id}`,
    account,
    repo,
    agent: null,
    workspace: "issue",
    branch: `gitoodo/${String(number)}-fix`,
    issue: number,
    started_at: Date.now(),
    ended: false,
    kept: false,
    holds: null,
    terminal: true,
  };
  sessions.push(session);
  return session;
}
