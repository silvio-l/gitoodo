// The repo page's item view (#492): a forge thread split into what the app knows how to show,
// question cards and their answers, and the pulls and issues an item is linked with. Pure.

import { parseAnswer } from "../../question/answer";
import { parseQuestions } from "../../question/parse";
import type { ParsedAnswer, QuestionBlock } from "../../question/types";
import type { ChecksState, ClosedIssue, Comment, IssueKind, PullStatus } from "../../core/types";
import type { RepoItem } from "./repoItems";

export interface ThreadEntry {
  readonly comment: Comment;
  /** Question blocks in the comment (the Gitoodo format, docs/question-format.md). */
  readonly questions: readonly QuestionBlock[];
  /** The comment is an answer card written by the app. */
  readonly answer: ParsedAnswer | undefined;
  /** Ids of this comment's question blocks no later comment answers. */
  readonly unanswered: readonly string[];
}

/** Comments in order with their question blocks and answers recognised. */
export function threadEntries(comments: readonly Comment[]): ThreadEntry[] {
  const parsed = comments.map((comment) => ({
    comment,
    questions: parseQuestions(comment.body),
    answer: parseAnswer(comment.body),
  }));
  return parsed.map((entry, i) => {
    const later = new Set(
      parsed.slice(i + 1).flatMap((p) => (p.answer === undefined ? [] : [p.answer.blockId])),
    );
    return {
      ...entry,
      unanswered: entry.questions.map((q) => q.id).filter((id) => !later.has(id)),
    };
  });
}

/** One pull or issue the item is linked with. */
export interface ItemLink {
  readonly kind: IssueKind;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  /** Checks of a linked pull; `null` for an issue. */
  readonly checks: ChecksState | null;
}

/**
 * For an issue, the open pulls that close it; for a pull, the issues it closes (by the pull's
 * own `linked_issues`, titled from the list where the issue is open).
 */
export function itemLinks(
  item: Pick<RepoItem, "kind" | "number">,
  pulls: readonly PullStatus[],
  items: readonly RepoItem[],
): ItemLink[] {
  if (item.kind === "issue") {
    return pulls
      .filter((p) => p.linked_issues.includes(item.number))
      .map((p) => ({
        kind: "pull",
        number: p.number,
        title: p.title,
        url: p.html_url,
        checks: p.checks,
      }));
  }
  const pull = pulls.find((p) => p.number === item.number);
  return (pull?.linked_issues ?? []).map((number) => {
    const issue = items.find((i) => i.kind === "issue" && i.number === number);
    return {
      kind: "issue",
      number,
      title: issue?.title ?? "",
      url: issue?.url ?? "",
      checks: null,
    };
  });
}

const parseTime = (iso: string): number => {
  const at = Date.parse(iso);
  return Number.isNaN(at) ? 0 : at;
};

/** A closed issue or pull of `closedItems` as a list row. */
export function closedItem(account: string, issue: ClosedIssue): RepoItem {
  const closedAt = issue.closed_at === null ? 0 : parseTime(issue.closed_at);
  return {
    id: `${issue.kind === "pull" ? "p" : "i"}:${String(issue.number)}`,
    kind: issue.kind,
    account,
    repo: issue.repo,
    number: issue.number,
    title: issue.title,
    url: issue.html_url,
    labels: issue.labels,
    body: issue.body,
    assignees: issue.assignees,
    bucket: "closed",
    status: null,
    updated: parseTime(issue.updated_at),
    checks: null,
    score: 0,
    // Without a closing time the last movement is the best guess.
    closedAt: closedAt === 0 ? parseTime(issue.updated_at) : closedAt,
    merged: issue.kind === "pull" && issue.merged,
  };
}

/**
 * An issue the page's list does not hold (not loaded, closed, or known only to the sidebar): its
 * sheet opens with the number and reads title, state and thread from the forge by itself.
 */
export function itemStub(account: string, repo: string, number: number): RepoItem {
  return {
    id: `i:${String(number)}`,
    kind: "issue",
    account,
    repo,
    number,
    title: `#${String(number)}`,
    url: "",
    labels: [],
    body: "",
    assignees: [],
    bucket: "open",
    status: null,
    updated: 0,
    checks: null,
    score: 0,
  };
}

/** `loaded` with `page` appended; an item already there (the list moved between pages) stays once. */
export function appendPage(loaded: readonly RepoItem[], page: readonly RepoItem[]): RepoItem[] {
  const seen = new Set(loaded.map((i) => i.id));
  return [...loaded, ...page.filter((i) => !seen.has(i.id))];
}

/** `loaded` with what `page` has new put first (a first page read again); each item stays once. */
export function prependPage(loaded: readonly RepoItem[], page: readonly RepoItem[]): RepoItem[] {
  const fresh = new Map(page.map((i) => [i.id, i]));
  return [...page, ...loaded.filter((i) => !fresh.has(i.id))];
}

/** Whether a comment draft can go out: something to say and nothing on its way. */
export function canSend(draft: string, sending: boolean): boolean {
  return !sending && draft.trim() !== "";
}
