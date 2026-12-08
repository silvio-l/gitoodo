// What "Asked of me" lists on landing (#919): the same set the header's "needs you" and the
// badge count. Above the questions the parts of the status only the user can fix and the merges a
// repository setting refuses; then the approvals and the questions and tasks of repos with the
// autopilot on. What waits in repos without the autopilot is the quiet "N more" at the end and
// counts nowhere. Pure logic.

import type { SnapshotEvent } from "../../core/types";
import { intakeItems, isIntakeApproval, type IntakeItem } from "./intake";
import { groupQuestions, type QuestionItem } from "./model";
import { autopilotScope, splitByScope } from "./scope";

export interface Landing {
  /** Open questions and tasks of repos with the autopilot on (or every repo, `autopilot: null`). */
  readonly questions: readonly QuestionItem[];
  /** Open approvals of the same repos, shown in their bundles above the questions. */
  readonly approvals: readonly IntakeItem[];
  /** Open questions, tasks and approvals of the other repos: the "N more" note only. */
  readonly others: number;
}

/** Whether `item` is an approval (answered in its bundle, not in the list, #705). */
export function isApprovalItem(item: QuestionItem): boolean {
  return isIntakeApproval(item.entry.blocks.at(-1));
}

/** The landing of "Asked of me" from the snapshots; `isOpen` drops what was answered in the app. */
export function landing(
  snapshots: readonly SnapshotEvent[],
  isOpen: (item: QuestionItem) => boolean,
): Landing {
  const every = groupQuestions(snapshots).flatMap((g) => g.items);
  const { inside, outside } = splitByScope(every, autopilotScope(snapshots));
  const questions = inside.filter((item) => isOpen(item) && !isApprovalItem(item));
  const approvals = intakeItems(inside, isOpen);
  const others =
    outside.filter((item) => isOpen(item) && !isApprovalItem(item)).length +
    intakeItems(outside, isOpen).length;
  return { questions, approvals, others };
}

/** How many entries the landing lists: the cards above (`cards`), approvals and questions. */
export function landingCount(view: Landing, cards: number): number {
  return cards + view.approvals.length + view.questions.length;
}
