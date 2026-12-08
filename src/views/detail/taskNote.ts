// The comment that finishes a task (#838, #858): the fixed lead plus the person's optional note,
// on a hand-back marked as their instruction to the worker (docs/question-format.md,
// "Instructions"). Notes are kept per issue while the app runs, so switching tasks loses nothing.

import type { TaskComment } from "../../core/api";
import { lang, tFor, type Lang } from "../../i18n";
import type { ItemRef } from "../../state/router";
import { noteText } from "../../ui/NoteField";

export type TaskFinishing = "done" | "hand_back";

/**
 * The lead, note and label for finishing a task as `how`; `me` is the account's login. The fixed
 * lead and label are in `language`, the language on the forge (#980); the note stays as written.
 */
export function taskComment(
  how: TaskFinishing,
  note: string,
  me: string | undefined,
  language: Lang = lang,
): TaskComment {
  const t = tFor.bind(null, language);
  const text = noteText(note);
  const user = me === undefined || me === "" ? null : `@${me}`;
  if (how === "done") {
    return {
      lead: t("tasks.noteDone"),
      note: text,
      label: user === null ? t("tasks.remark") : t("tasks.remarkBy", { user }),
    };
  }
  return {
    lead: text === null ? t("tasks.noteHandBack") : t("tasks.noteHandBackWith"),
    note: text,
    label: user === null ? t("tasks.instruction") : t("tasks.instructionBy", { user }),
  };
}

const notes = new Map<string, string>();

function key(item: ItemRef): string {
  return `${item.account}/${item.repo}#${String(item.number)}`;
}

/** The unsent note of a task. */
export function loadTaskNote(item: ItemRef): string {
  return notes.get(key(item)) ?? "";
}

/** Keeps `text` as the task's unsent note; an empty one is dropped. */
export function saveTaskNote(item: ItemRef, text: string): void {
  if (text.trim() === "") notes.delete(key(item));
  else notes.set(key(item), text);
}
