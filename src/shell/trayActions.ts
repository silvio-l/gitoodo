// Quick actions of a question in the tray panel, over the commands that exist today:
// open in the forge (`open_url`), mark read (`mark_seen`) and snooze (`snooze_question`).

import { markSeen, openUrl, snoozeQuestion, unsnoozeQuestion } from "../core/api";
import type { QuestionEntry } from "../core/types";
import { questionKey } from "../state/seen";
import { type SnoozePreset, snoozeUntil } from "../state/snooze";

/** @public */
export function openQuestion(entry: Pick<QuestionEntry, "url">): Promise<void> {
  return openUrl(entry.url);
}

/** @public */
export function markQuestionRead(
  account: string,
  entry: Pick<QuestionEntry, "repo" | "number">,
): Promise<void> {
  return markSeen(account, [questionKey(entry.repo, entry.number)]);
}

/** Snoozes the question; resolves with its wake-up time in unix seconds (#1065). */
export async function snoozeQuestionFor(
  account: string,
  entry: Pick<QuestionEntry, "repo" | "number">,
  preset: SnoozePreset,
): Promise<number> {
  const until = snoozeUntil(preset, new Date());
  await snoozeQuestion(account, questionKey(entry.repo, entry.number), until);
  return until;
}

/** @public */
export function unsnoozeQuestionOf(
  account: string,
  entry: Pick<QuestionEntry, "repo" | "number">,
): Promise<void> {
  return unsnoozeQuestion(account, questionKey(entry.repo, entry.number));
}
