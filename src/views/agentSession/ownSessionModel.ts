// The user's own sessions per repository (#991): what the start dialog and the repository's work
// area share. A started session tells the work area to read its list again and to open the new
// one large; the rest is pure, so it is tested without a DOM.

import type { AgentChoice, CleanupAction, OwnSession } from "../../core/agentSession";
import type { AgentGateView } from "../../core/agentUsage";
import type { AgentKind, DispatcherStatusReply, SessionWorkspace } from "../../core/types";
import { t, tp } from "../../i18n";

/**
 * The agent preselected in the dialog: the last one used for the repo, else the chat agent, else
 * the first ready one. With nothing found the chat agent stays, so its error names it.
 */
export function preselectAgent(
  last: AgentKind | undefined,
  chat: AgentKind,
  installed: readonly AgentKind[],
): AgentKind {
  if (last !== undefined && installed.includes(last)) return last;
  if (installed.length === 0 || installed.includes(chat)) return chat;
  return installed[0] ?? chat;
}

/**
 * Whether `choice` is installed and signed in on this computer (#2420): uses `ready` from the core
 * (falling back to `installed` for older cores), and excludes agents the running dispatcher
 * already knows are signed out or past their subscription login here. Agents with 0 % worker share
 * stay included.
 */
export function choiceReady(choice: AgentChoice, status: DispatcherStatusReply | null): boolean {
  if (!(choice.ready ?? choice.installed)) return false;
  const dispatcher = status?.state === "running" ? status.status : null;
  if (dispatcher === null) return true;
  if (dispatcher.signed_out?.["local"]?.includes(choice.kind) === true) return false;
  const provider = dispatcher.providers?.find((p) => p.agent === choice.kind);
  if (provider === undefined) return true;
  if (provider.subscription_ended === true) return false;
  if (provider.usage.problem?.kind === "not_signed_in") return false;
  return true;
}

/** The agents offered in the start dialog: only those installed and signed in here (#2420). */
export function readyChoices(
  choices: readonly AgentChoice[],
  status: DispatcherStatusReply | null,
): readonly AgentChoice[] {
  return choices.filter((choice) => choiceReady(choice, status));
}

/**
 * The active selection of the start dialog's agent dropdown (#2420): keeps the user's pick while
 * it is still offered, otherwise picks the repo's last / chat / first ready agent, or falls back
 * to the plain terminal when no agent is ready and the terminal is offered.
 */
export function activeSelection(input: {
  readonly ready: readonly AgentKind[];
  readonly offerTerminal: boolean;
  readonly picked: AgentKind | "terminal" | null;
  readonly last: AgentKind | undefined;
  readonly chat: AgentKind;
}): { readonly plain: boolean; readonly agent: AgentKind | null } {
  if (input.picked === "terminal" && input.offerTerminal) {
    return { plain: true, agent: null };
  }
  if (input.picked !== null && input.picked !== "terminal" && input.ready.includes(input.picked)) {
    return { plain: false, agent: input.picked };
  }
  if (input.ready.length > 0) {
    return { plain: false, agent: preselectAgent(input.last, input.chat, input.ready) };
  }
  if (input.offerTerminal) {
    return { plain: true, agent: null };
  }
  return { plain: false, agent: input.chat };
}

interface Started {
  /** `account/owner/name`. */
  readonly repo: string;
  readonly id: string;
}

let started: Started | null = null;
let version = 0;
const listeners = new Set<() => void>();

/** Says that `session` started: the work area of its repo shows it and opens it large. */
export function announceStarted(session: OwnSession): void {
  started = { repo: `${session.account}/${session.repo}`, id: session.id };
  version += 1;
  for (const listener of listeners) listener();
}

export function subscribeStarted(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The counter of starts, for `useSyncExternalStore`. */
export function startedVersion(): number {
  return version;
}

/** The session that started last in `repo` (`account/owner/name`), once; `null` otherwise. */
export function takeStarted(repo: string): string | null {
  if (started?.repo !== repo) return null;
  const id = started.id;
  started = null;
  return id;
}

/** Whether a running own session already works in the repo's working copy. */
export function copyInUse(sessions: readonly OwnSession[]): boolean {
  return sessions.some((s) => !s.ended && s.workspace === "local_copy");
}

/**
 * The workspace preselected: the last one used for the repo, else the working copy, unless a
 * session of the person already works there; then a fresh worktree keeps the two apart.
 */
export function preselectWorkspace(
  last: SessionWorkspace | undefined,
  sessions: readonly OwnSession[],
): SessionWorkspace {
  if (copyInUse(sessions)) return "worktree";
  return last ?? "local_copy";
}

/** The usage limit `agent` waits for right now (#1036), from the dispatcher's gates. */
export function limitOf(
  gates: readonly AgentGateView[] | null,
  agent: AgentKind,
): AgentGateView | null {
  return gates?.find((g) => g.id === agent && g.gate.kind === "limit") ?? null;
}

/** Running sessions first (newest first), ended ones after them. */
export function sessionOrder(sessions: readonly OwnSession[]): readonly OwnSession[] {
  return [...sessions].sort(
    (a, b) => Number(a.ended) - Number(b.ended) || b.started_at - a.started_at,
  );
}

/** What a kept worktree holds, in words; unknown contents say so (they count as work). */
export function holdsText(session: OwnSession): string {
  const holds = session.holds;
  if (holds?.known !== true) return t("ownSession.holdsUnknown");
  if (holds.leftover === true && holds.commits === 0) return t("ownSession.holdsLeftover");
  const parts: string[] = [];
  if (holds.commits > 0) parts.push(tp("hygiene.holdsCommits", holds.commits));
  if (holds.dirty) parts.push(t("hygiene.holdsDirty"));
  return parts.length === 0 ? t("hygiene.holdsUnsaved") : parts.join(" · ");
}

/** The visible line while a cleanup choice runs: pushing takes longest, so it says so. */
export function cleanupProgress(action: CleanupAction | null): string {
  if (action === "push" || action === "backup") return t("ownSession.pushing");
  if (action === "discard") return t("ownSession.removing");
  return t("ownSession.working");
}
