// Bundled approvals of foreign contributions (#705): every open intake approval question, answered
// one by one with the keyboard or for a whole group at once. Pure logic; the view in
// IntakeBundle.tsx only renders it.
//
// Safety rules (the answer makes a stranger's issue workable for an AI agent):
// - nothing is ever preselected or answered by default; every answer is an explicit yes or no,
// - a group answer ("all by this author", "all in this repo", "all") names its count in a
//   confirmation first and answers only the items that are still open,
// - an answer is held back for `UNDO_MS` (a group answer for `GROUP_UNDO_MS`) and can be taken
//   back until it is sent; one undo takes back a whole group answer.

import type { CoreAnswer, IssueKind } from "../../core/types";
import type { QuestionBlock } from "../../question/types";
import type { MessageKey } from "../../i18n";
import type { QuestionItem } from "./model";

/** How long an answer waits before it is sent, so it can still be undone. */
export const UNDO_MS = 5_000;

/** How long a group answer waits: it covers many items, so there is more time to take it back. */
export const GROUP_UNDO_MS = 10_000;

/** At most this many answers are posted at the same time, so a group answer never floods the forge. */
export const MAX_PARALLEL_POSTS = 4;

/** Block id prefix of the classifier's approval question (crates/core/src/orchestration/intake.rs). */
const APPROVAL_PREFIX = "intake-approval-";

export interface IntakeItem {
  /** Stable across syncs: account, repo, number and block id (a re-asked question is new). */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly kind: IssueKind;
  readonly title: string;
  /** Who opened the issue or pull request; empty when the core did not send it. */
  readonly author: string;
  readonly url: string;
  /** Id of the approval block the answer refers to. */
  readonly blockId: string;
  /** Epoch ms when the wait started; 0 if unknown. */
  readonly since: number;
  /**
   * The issue a worker was on when it proposed this follow-up or part of a split (#950, #1012), as
   * a reference: `#n`, or `owner/repo#n` for a follow-up from another repository (#2683); `null`
   * for a contribution of a person. Read from the marker the dispatcher writes into every
   * follow-up and part it opens.
   */
  readonly parent: string | null;
}

/**
 * The marker of a worker follow-up or of a part of a split issue
 * (crates/core/src/orchestration/follow_up.rs); a follow-up from another repository carries
 * `repo=owner/name` after the parent (#2683).
 */
const FOLLOW_UP = /<!-- gitoodo:(?:follow-up|part) parent=(\d+)(?: repo=([A-Za-z0-9._/-]+))?/;

/**
 * The parent issue named by the follow-up or part marker in `body` as a reference (`#n`, or
 * `owner/repo#n` from another repository), else `null`.
 */
export function followUpParent(body: string): string | null {
  const found = FOLLOW_UP.exec(body);
  if (found === null) return null;
  return `${found[2] ?? ""}#${found[1] ?? ""}`;
}

/** Whether `block` is the classifier's approval question to a foreign contribution. */
export function isIntakeApproval(block: QuestionBlock | undefined): block is QuestionBlock {
  return (
    block?.kind === "approval" &&
    block.id.startsWith(APPROVAL_PREFIX) &&
    block.questions[0]?.kind === "yesno"
  );
}

export function itemKey(account: string, repo: string, number: number, blockId: string): string {
  return `${account}\u0000${repo}#${String(number)}\u0000${blockId}`;
}

/**
 * The open intake approvals among `items`, longest waiting first (unknown times count as oldest),
 * then by repo and number. Only the newest block of an issue counts, as in the detail view.
 */
export function intakeItems(
  items: readonly QuestionItem[],
  isOpen: (item: QuestionItem) => boolean,
): IntakeItem[] {
  const found: IntakeItem[] = [];
  for (const item of items) {
    const block = item.entry.blocks.at(-1);
    if (!isOpen(item) || !isIntakeApproval(block)) continue;
    const { entry } = item;
    found.push({
      key: itemKey(item.account, entry.repo, entry.number, block.id),
      account: item.account,
      repo: entry.repo,
      number: entry.number,
      kind: entry.kind,
      title: entry.title,
      author: entry.author ?? "",
      url: entry.url,
      blockId: block.id,
      since: item.since,
      parent: followUpParent(entry.body),
    });
  }
  return found.sort(
    (a, b) => a.since - b.since || a.repo.localeCompare(b.repo) || a.number - b.number,
  );
}

/** One explicit answer: `yes` is always set by the user, never assumed. */
export interface Decision {
  readonly key: string;
  readonly yes: boolean;
  /** Epoch ms of the answer; it is sent once its undo window passed. */
  readonly at: number;
  /** Set when the answer was given to a whole group; one undo takes back the whole group. */
  readonly group?: string;
  /** The person's note, posted with the answer (docs/question-format.md, "Notes"). */
  readonly note?: string;
}

/** The undo window of `decision`. */
export function undoWindow(decision: Decision): number {
  return decision.group === undefined ? UNDO_MS : GROUP_UNDO_MS;
}

/** Whether a deleted account opened the item: Forgejo and Gitea show it as `Ghost`, GitHub and GitLab as `ghost`. */
export function isDeletedAuthor(author: string): boolean {
  return author.toLowerCase() === "ghost";
}

/** What the bundle groups by. */
export type IntakeGrouping = "repo" | "author";

/** Where a bundle offers its answers for many and how the bar's pair is worded. */
export interface BundleAnswers {
  readonly yes: MessageKey;
  readonly no: MessageKey;
  /** Whether each group has its own pair besides the bar's. */
  readonly perGroup: boolean;
}

/**
 * With one group the bar's "Approve all / Refuse all" is the group's answer: one pair, in the bar.
 * With several each group keeps its pair and the bar says that it answers in all of them, so the
 * two never read alike.
 */
export function bundleAnswers(groups: number, grouping: IntakeGrouping): BundleAnswers {
  if (groups <= 1) {
    return { yes: "questions.intakeGroupYes", no: "questions.intakeGroupNo", perGroup: false };
  }
  return grouping === "repo"
    ? { yes: "questions.intakeAllReposYes", no: "questions.intakeAllReposNo", perGroup: true }
    : { yes: "questions.intakeAllAuthorsYes", no: "questions.intakeAllAuthorsNo", perGroup: true };
}

export interface IntakeGroup {
  /** Stable across syncs: the account and repo, or the author (any case). */
  readonly key: string;
  /** The repo's full name, or the author's login (empty when unknown). */
  readonly name: string;
  readonly items: readonly IntakeItem[];
}

/**
 * The items grouped by repo or by author, the largest group first, then by name. Inside a group
 * the list order (longest waiting first) stays.
 */
export function groupIntake(items: readonly IntakeItem[], by: IntakeGrouping): IntakeGroup[] {
  const groups = new Map<string, { name: string; items: IntakeItem[] }>();
  for (const item of items) {
    const key = by === "repo" ? `${item.account}\u0000${item.repo}` : item.author.toLowerCase();
    const name = by === "repo" ? item.repo : item.author;
    const group = groups.get(key);
    if (group === undefined) groups.set(key, { name, items: [item] });
    else group.items.push(item);
  }
  return [...groups]
    .map(([key, g]) => ({ key, name: g.name, items: g.items }))
    .sort((a, b) => b.items.length - a.items.length || a.name.localeCompare(b.name));
}

/**
 * Answers every item of `keys` that still needs an answer with the same explicit `yes`, as one
 * group answer `group` (one undo takes it back). Items already answered or unknown are left as
 * they are; the session is unchanged when nothing is left to answer.
 */
export function decideGroup(
  items: readonly IntakeItem[],
  session: IntakeSession,
  keys: readonly string[],
  yes: boolean,
  now: number,
  group: string,
  note: string | null = null,
): IntakeSession {
  const known = new Set(items.map((item) => item.key));
  const open = [...new Set(keys)].filter((key) => known.has(key) && isUndecided(session, key));
  if (open.length === 0) return session;
  const next: IntakeSession = {
    ...session,
    waiting: [
      ...session.waiting,
      ...open.map((key) => ({ key, yes, at: now, group, ...(note === null ? {} : { note }) })),
    ],
    failed: session.failed.filter((k) => !open.includes(k)),
  };
  const cursor = session.cursor;
  const stays = cursor !== null && isUndecided(next, cursor);
  return { ...next, cursor: stays ? cursor : null };
}

/** The newest group answer still in its undo window: its id, answer and how many items it holds. */
export function pendingGroup(session: IntakeSession): {
  readonly group: string;
  readonly yes: boolean;
  readonly count: number;
  readonly at: number;
} | null {
  const last = session.waiting.at(-1);
  if (last?.group === undefined) return null;
  const count = session.waiting.filter((d) => d.group === last.group).length;
  return { group: last.group, yes: last.yes, count, at: last.at };
}

export interface IntakeSession {
  /** Answers still in their undo window, in the order they were given. */
  readonly waiting: readonly Decision[];
  /** Answers being posted right now; they can no longer be undone. */
  readonly sending: readonly Decision[];
  /** Keys whose answer was posted. */
  readonly sent: readonly string[];
  /** Keys whose post failed; they need an answer again and show the failure. */
  readonly failed: readonly string[];
  /** Focused item; `null` follows the first unanswered one. */
  readonly cursor: string | null;
}

export const EMPTY_SESSION: IntakeSession = {
  waiting: [],
  sending: [],
  sent: [],
  failed: [],
  cursor: null,
};

/** The answer given to `key` in this session (waiting or sending), if any. */
export function decisionOf(session: IntakeSession, key: string): Decision | undefined {
  return session.waiting.find((d) => d.key === key) ?? session.sending.find((d) => d.key === key);
}

/** Whether `key` still needs an answer: not answered, not being sent, not sent. */
export function isUndecided(session: IntakeSession, key: string): boolean {
  return decisionOf(session, key) === undefined && !session.sent.includes(key);
}

/** The items that still need an answer, in list order. */
export function undecided(items: readonly IntakeItem[], session: IntakeSession): IntakeItem[] {
  return items.filter((item) => isUndecided(session, item.key));
}

/** The focused item: the cursor while it still needs an answer, else the first that does. */
export function focused(items: readonly IntakeItem[], session: IntakeSession): IntakeItem | null {
  const open = undecided(items, session);
  return open.find((item) => item.key === session.cursor) ?? open[0] ?? null;
}

/** The first unanswered item after `key` in list order, wrapping round; `null` if none is left. */
function nextAfter(items: readonly IntakeItem[], session: IntakeSession, key: string) {
  const at = items.findIndex((item) => item.key === key);
  const rotated = at < 0 ? items : [...items.slice(at + 1), ...items.slice(0, at)];
  return rotated.find((item) => item.key !== key && isUndecided(session, item.key)) ?? null;
}

/**
 * Answers exactly one item. Refused (session unchanged) when the item is not in the list or
 * already answered. The focus moves on to the next unanswered item.
 */
export function decide(
  items: readonly IntakeItem[],
  session: IntakeSession,
  key: string,
  yes: boolean,
  now: number,
): IntakeSession {
  if (!items.some((item) => item.key === key) || !isUndecided(session, key)) return session;
  const next: IntakeSession = {
    ...session,
    waiting: [...session.waiting, { key, yes, at: now }],
    failed: session.failed.filter((k) => k !== key),
  };
  return { ...next, cursor: nextAfter(items, next, key)?.key ?? null };
}

/**
 * Takes back the newest answer that is still in its undo window; the focus returns to it. A group
 * answer is taken back as a whole (its parts that are still waiting). An answer already being
 * sent stays.
 */
export function undo(session: IntakeSession, now: number): IntakeSession {
  const last = session.waiting.at(-1);
  if (last === undefined || now - last.at >= undoWindow(last)) return session;
  if (last.group !== undefined) {
    const waiting = session.waiting.filter((d) => d.group !== last.group);
    const first = session.waiting.find((d) => d.group === last.group);
    return { ...session, waiting, cursor: first?.key ?? last.key };
  }
  return { ...session, waiting: session.waiting.slice(0, -1), cursor: last.key };
}

/** Takes back the answer of `key` while it is still in its undo window (the row's own button). */
export function undoKey(session: IntakeSession, key: string, now: number): IntakeSession {
  const found = session.waiting.find((d) => d.key === key);
  if (found === undefined || now - found.at >= undoWindow(found)) return session;
  return { ...session, waiting: session.waiting.filter((d) => d !== found), cursor: key };
}

/**
 * Moves the answers whose undo window passed to `sending` and returns them to post. With
 * `flush` every waiting answer goes (the view closes; the answers were given explicitly).
 */
export function takeDue(
  session: IntakeSession,
  now: number,
  flush = false,
): { session: IntakeSession; due: Decision[] } {
  const due = session.waiting.filter((d) => flush || now - d.at >= undoWindow(d));
  if (due.length === 0) return { session, due };
  return {
    session: {
      ...session,
      waiting: session.waiting.filter((d) => !due.includes(d)),
      sending: [...session.sending, ...due],
    },
    due,
  };
}

/** The answer of `key` was posted. */
export function markSent(session: IntakeSession, key: string): IntakeSession {
  return {
    ...session,
    sending: session.sending.filter((d) => d.key !== key),
    sent: session.sent.includes(key) ? session.sent : [...session.sent, key],
  };
}

/** Posting the answer of `key` failed: the item needs an answer again and shows the failure. */
export function markFailed(session: IntakeSession, key: string): IntakeSession {
  return {
    ...session,
    sending: session.sending.filter((d) => d.key !== key),
    failed: session.failed.includes(key) ? session.failed : [...session.failed, key],
  };
}

/** Moves the focus among the unanswered items without answering (skipping is allowed). */
export function move(
  items: readonly IntakeItem[],
  session: IntakeSession,
  delta: 1 | -1,
): IntakeSession {
  const open = undecided(items, session);
  const current = focused(items, session);
  if (current === null || open.length === 0) return session;
  const at = open.findIndex((item) => item.key === current.key);
  const target = open[(at + delta + open.length) % open.length];
  return target === undefined ? session : { ...session, cursor: target.key };
}

export type IntakeAction = "yes" | "no" | "undo" | "next" | "previous";

/**
 * The action of a key press in the bundle. Y and J (Ja) answer yes, N answers no, U, Backspace
 * or Cmd/Ctrl+Z undo, the arrow keys move without answering. Enter and Space never answer, so
 * no key confirms a default. Yes/no with a modifier is left to the system.
 */
export function keyAction(event: {
  readonly key: string;
  readonly metaKey: boolean;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
}): IntakeAction | null {
  const key = event.key.toLowerCase();
  const modified = event.metaKey || event.ctrlKey || event.altKey;
  if (key === "z" && (event.metaKey || event.ctrlKey) && !event.altKey) return "undo";
  if (modified) return null;
  switch (key) {
    case "y":
    case "j":
      return "yes";
    case "n":
      return "no";
    case "u":
    case "backspace":
      return "undo";
    case "arrowdown":
      return "next";
    case "arrowup":
      return "previous";
    default:
      return null;
  }
}

/** The answer posted for a decision: question 1 of the approval block, yes or no. */
export function approvalAnswer(decision: Decision): CoreAnswer[] {
  return [{ kind: "yesno", number: 1, yes: decision.yes }];
}

/** What posting an answer returns; `created_at` is the RFC 3339 time of the comment. */
export interface PostedAnswer {
  readonly created_at: string;
}

/**
 * Holds the bundle's answers outside the view, so an answer posted while the view closes (or
 * whose post fails after it closed) still ends in `sent` or `failed`, and the failure shows when
 * the view opens again. Every answer is posted for the item it was given to, even when the list
 * changed in between; nothing counts as sent without a successful post.
 */
export interface IntakeOutbox {
  get: () => IntakeSession;
  subscribe: (listener: (session: IntakeSession) => void) => () => void;
  change: (update: (session: IntakeSession) => IntakeSession) => void;
  /** Remembers the item an answer is given to; `send` posts to it. */
  remember: (item: IntakeItem) => void;
  /** Posts `decision`; `onSent` runs after the forge accepted it. */
  send: (decision: Decision, onSent: (item: IntakeItem, at: string) => void) => Promise<void>;
}

/** The core's `already_answered`: another client answered this item first (#1873). */
function isAlreadyAnswered(error: unknown): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    (error as { readonly kind?: unknown }).kind === "already_answered"
  );
}

export function createOutbox(
  post: (item: IntakeItem, decision: Decision) => Promise<PostedAnswer>,
  parallel = MAX_PARALLEL_POSTS,
): IntakeOutbox {
  let session = EMPTY_SESSION;
  // Posts beyond `parallel` wait here and start one by one as earlier posts finish.
  let running = 0;
  const queue: (() => void)[] = [];
  const slot = () =>
    new Promise<void>((resolve) => {
      if (running < parallel) {
        running += 1;
        resolve();
      } else {
        queue.push(() => {
          running += 1;
          resolve();
        });
      }
    });
  const release = () => {
    running -= 1;
    queue.shift()?.();
  };
  const items = new Map<string, IntakeItem>();
  const listeners = new Set<(session: IntakeSession) => void>();
  const change = (update: (s: IntakeSession) => IntakeSession) => {
    const next = update(session);
    if (next === session) return;
    session = next;
    listeners.forEach((listener) => {
      listener(session);
    });
  };
  return {
    get: () => session,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    change,
    remember: (item) => {
      items.set(item.key, item);
    },
    send: async (decision, onSent) => {
      const item = items.get(decision.key);
      if (item === undefined) {
        change((s) => markFailed(s, decision.key));
        return;
      }
      await slot();
      try {
        const posted = await post(item, decision);
        change((s) => markSent(s, decision.key));
        onSent(item, posted.created_at);
      } catch (error) {
        // Answered first elsewhere (#1873): done, not failed; the `answered` event hides it.
        if (isAlreadyAnswered(error)) change((s) => markSent(s, decision.key));
        else change((s) => markFailed(s, decision.key));
      } finally {
        release();
      }
    },
  };
}
