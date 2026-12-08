// Tasks for the human: waiting items without a question block (`needs-human` with only a
// description and maybe a checklist). They ask for a hands-on step, not a decision, so the list,
// the sheet and the counters show them apart from questions and approvals (docs/counters.md).

import type { ChecklistItem, Counts, QuestionEntry } from "../../core/types";
import { isIntakeApproval } from "./intake";

/** What a waiting item asks of the human. */
export type WaitKind = "question" | "task" | "approval";

/**
 * Mirrors `account_counts` in crates/core/src/sync/counts.rs: the approval of a foreign
 * contribution by its newest card, a task when no question block is open, else a question.
 */
export function waitKind(entry: QuestionEntry): WaitKind {
  if (isIntakeApproval(entry.blocks.at(-1))) return "approval";
  return isTask(entry) ? "task" : "question";
}

/** Mirrors `is_task` in crates/core/src/human_task.rs. */
export function isTask(entry: QuestionEntry): boolean {
  return entry.blocks.length === 0;
}

/** One part of the list head, e.g. "6 Fragen". */
export interface HeadPart {
  readonly kind: WaitKind;
  readonly count: number;
}

/**
 * The parts of "6 Fragen · 3 Aufgaben · 161 Freigaben": only kinds with something waiting, in
 * that order. Counts of an older core without `tasks` read as zero tasks.
 */
export function headParts(counts: Counts | null): readonly HeadPart[] {
  if (counts === null) return [];
  const parts: HeadPart[] = [
    { kind: "question", count: counts.questions },
    { kind: "task", count: counts.tasks ?? 0 },
    { kind: "approval", count: counts.approvals ?? 0 },
  ];
  return parts.filter((part) => part.count > 0);
}

/** One part of the filtered head, e.g. "2 von 4 Fragen": what shows of what is open. */
export interface FilteredHeadPart {
  readonly kind: "question" | "task";
  readonly shown: number;
  readonly total: number;
}

/**
 * The parts of "2 von 4 Fragen · 1 von 3 Aufgaben" under a filter: questions and tasks counted
 * apart, the same scheme as the unfiltered head. Kinds with nothing open drop out.
 */
export function filteredHeadParts(
  all: readonly QuestionEntry[],
  shown: readonly QuestionEntry[],
): readonly FilteredHeadPart[] {
  const tally = (list: readonly QuestionEntry[], task: boolean) =>
    list.filter((e) => isTask(e) === task).length;
  const parts: FilteredHeadPart[] = [
    { kind: "question", shown: tally(shown, false), total: tally(all, false) },
    { kind: "task", shown: tally(shown, true), total: tally(all, true) },
  ];
  return parts.filter((part) => part.total > 0);
}

/** Ticked and all items of a checklist. */
export function progress(items: readonly ChecklistItem[]): {
  readonly done: number;
  readonly total: number;
} {
  return { done: items.filter((i) => i.checked).length, total: items.length };
}

/** `items` with item `index` set to `checked`, for the optimistic tick while the forge writes. */
export function withChecked(
  items: readonly ChecklistItem[],
  index: number,
  checked: boolean,
): readonly ChecklistItem[] {
  return items.map((item) => (item.index === index ? { ...item, checked } : item));
}
