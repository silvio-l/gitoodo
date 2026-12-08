// List logic of "Fragen an mich": age steps of the waiting bar and grouping by repo.

import { applyQuestions, isOverdue, type ListContext, type ListPrefs } from "../../core/listFilter";
import type { QuestionEntry, SnapshotEvent } from "../../core/types";

/**
 * What the empty list says (#714): `done` once an agent knows the question format (the questions
 * skill is in one of the agent skill folders), `teach` when none is found or the folders could not
 * be read, so the empty list offers the next step instead of looking finished; `checking` while
 * the folders are read. `found` holds one answer per folder: `true`/`false`, or `null` when that
 * folder could not be read.
 */
export type QuestionsEmpty = "done" | "teach" | "checking";

export function questionsEmpty(found: readonly (boolean | null)[] | null): QuestionsEmpty {
  if (found === null) return "checking";
  return found.some((seen) => seen === true) ? "done" : "teach";
}

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

/** Bar length step: 1 = under an hour, 2 = under a day, 3 = older. */
export type AgeStep = 1 | 2 | 3;

export function ageStep(waitedMs: number): AgeStep {
  if (waitedMs < HOUR_MS) return 1;
  if (waitedMs < DAY_MS) return 2;
  return 3;
}

export interface QuestionItem {
  readonly account: string;
  readonly entry: QuestionEntry;
  /** Epoch ms when the wait started; 0 if the core sent no parseable time. */
  readonly since: number;
}

export interface RepoGroup {
  /** Stable across syncs: account and repo (the same repo name may exist on two forges). */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  readonly items: readonly QuestionItem[];
}

function parseSince(value: string): number {
  const ms = Date.parse(value);
  return Number.isNaN(ms) ? 0 : ms;
}

/** Newest wait first; equal times by issue number, highest first. */
function byNewest(a: QuestionItem, b: QuestionItem): number {
  return b.since - a.since || b.entry.number - a.entry.number;
}

/**
 * Groups the questions of all accounts by repo. Inside a group the newest question comes first;
 * groups are ordered by their newest question, then by repo name.
 */
export function groupQuestions(snapshots: readonly SnapshotEvent[]): RepoGroup[] {
  const groups = new Map<string, { account: string; repo: string; items: QuestionItem[] }>();
  for (const snapshot of snapshots) {
    for (const entry of snapshot.questions) {
      const key = `${snapshot.account}\u0000${entry.repo}`;
      let group = groups.get(key);
      if (group === undefined) {
        group = { account: snapshot.account, repo: entry.repo, items: [] };
        groups.set(key, group);
      }
      group.items.push({
        account: snapshot.account,
        entry,
        since: parseSince(entry.waiting_since),
      });
    }
  }
  const result = [...groups].map(([key, g]) => ({ key, ...g, items: g.items.sort(byNewest) }));
  return result.sort((a, b) => {
    const [na, nb] = [a.items[0], b.items[0]];
    const diff = (nb?.since ?? 0) - (na?.since ?? 0);
    return diff || a.repo.localeCompare(b.repo);
  });
}

export function countQuestions(snapshots: readonly SnapshotEvent[]): number {
  return snapshots.reduce((sum, s) => sum + s.questions.length, 0);
}

/**
 * Groups already sorted questions by repo again: groups in the order of their first question,
 * questions in the given order (so the chosen sort decides both).
 */
export function regroup(items: readonly QuestionItem[]): RepoGroup[] {
  const groups = new Map<string, { account: string; repo: string; items: QuestionItem[] }>();
  for (const item of items) {
    const key = `${item.account}\u0000${item.entry.repo}`;
    let group = groups.get(key);
    if (group === undefined) {
      group = { account: item.account, repo: item.entry.repo, items: [] };
      groups.set(key, group);
    }
    group.items.push(item);
  }
  return [...groups].map(([key, g]) => ({ key, ...g }));
}

/** Attention tier of a question: 0 overdue and open, 1 open, 2 everything else (answered). */
function attention(item: QuestionItem, isOpen: (item: QuestionItem) => boolean, now: number) {
  if (!isOpen(item)) return 2;
  return isOverdue(item.entry, now) ? 0 : 1;
}

/**
 * What needs the user first (#491): overdue open questions, then the other open ones, then the
 * rest. Stable inside a tier, so the chosen sort (newest by default) still decides there.
 */
export function attentionFirst(
  items: readonly QuestionItem[],
  isOpen: (item: QuestionItem) => boolean,
  now: number,
): QuestionItem[] {
  return items
    .map((item, index) => ({ item, index, tier: attention(item, isOpen, now) }))
    .sort((a, b) => a.tier - b.tier || a.index - b.index)
    .map((x) => x.item);
}

/**
 * The questions "Fragen an mich" shows, filtered and sorted by the saved prefs and with what needs
 * the user first. Sorting by project keeps the plain alphabetical order the user asked for.
 * List and detail (next question) both use this, so they never disagree.
 */
export function shownQuestions(
  snapshots: readonly SnapshotEvent[],
  prefs: ListPrefs,
  ctx: ListContext,
  isOpen: (item: QuestionItem) => boolean,
): QuestionItem[] {
  const sorted = applyQuestions(
    groupQuestions(snapshots).flatMap((g) => g.items),
    prefs,
    ctx,
  );
  return prefs.sort === "project" ? sorted : attentionFirst(sorted, isOpen, ctx.now);
}

/** The questions in the order the list shows them: groups as `regroup` orders them, then rows. */
export function listOrder(shown: readonly QuestionItem[]): QuestionItem[] {
  return regroup(shown).flatMap((group) => group.items);
}

/**
 * The question to open after answering `current` (#245): the first still open question after it in
 * list order, wrapping round to the top; `current` itself is always skipped. With `current` not in
 * the list (filtered out) the search starts at the top. `null` once nothing open is left.
 */
export function nextOpenQuestion(
  ordered: readonly QuestionItem[],
  current: { readonly account: string; readonly repo: string; readonly number: number },
  isOpen: (item: QuestionItem) => boolean,
): { account: string; repo: string; number: number } | null {
  const isCurrent = (item: QuestionItem) =>
    item.account === current.account &&
    item.entry.repo === current.repo &&
    item.entry.number === current.number;
  const at = ordered.findIndex(isCurrent);
  const rotated = at < 0 ? ordered : [...ordered.slice(at + 1), ...ordered.slice(0, at)];
  const next = rotated.find((item) => !isCurrent(item) && isOpen(item));
  return next === undefined
    ? null
    : { account: next.account, repo: next.entry.repo, number: next.entry.number };
}
