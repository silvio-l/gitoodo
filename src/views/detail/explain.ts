// What a card shows beside the structured block (#949): the explanation the writer put around a
// question block, and the one line a task asks the human to do. Both come from untrusted forge
// text; callers render them through the sanitizing Markdown view.

import { prepareText } from "./markdown";

interface Source {
  readonly body: string;
  readonly comments: readonly { readonly body: string }[];
}

const marker = (id: string): string => `gitoodo:questions v2 id="${id}"`;

/**
 * The text around the block `id` in the comment (or issue body) that holds it, without the block
 * and without HTML comments; `null` when the writer put nothing around it.
 */
export function blockExplanation(entry: Source, id: string): string | null {
  const wanted = marker(id);
  const source =
    [...entry.comments].reverse().find((c) => c.body.includes(wanted))?.body ??
    (entry.body.includes(wanted) ? entry.body : null);
  if (source === null) return null;
  const rest = prepareText(source, true)
    .replace(/\n{3,}/g, "\n\n")
    .trim();
  return rest === "" ? null : rest;
}

/** Explanations longer than this start folded on the card. */
const FOLD_CHARS = 480;

/** Whether an explanation starts folded (#949): only a long one, so a short note is never hidden. */
export const startsFolded = (text: string): boolean => text.length > FOLD_CHARS;

/**
 * A "To do:" line in any app language, also bulleted or bold: `To do: Rotate the key`,
 * `- **Zu tun:** Schlüssel tauschen`.
 */
const TO_DO_RE =
  /^[ \t]*(?:[-*+][ \t]+)?(?:\*\*|__)?(?:to ?do|zu tun|por hacer|a hacer|待办|要做的事|करना है|المطلوب)(?:\*\*|__)?[ \t]*:(?:\*\*|__)?[ \t]*(\S.*)$/im;

/**
 * What the human is to do for a task (#949): a "To do:" line from the newest comment that has one,
 * else from the issue body; `null` when the writer named no step (an open checklist item is not
 * repeated here, the checklist shows right below).
 */
export function taskToDo(entry: Source): string | null {
  for (const text of [...entry.comments.map((c) => c.body).reverse(), entry.body]) {
    const found = TO_DO_RE.exec(prepareText(text, true));
    const line = found?.[1]?.replace(/(?:\*\*|__)$/, "").trim();
    if (line !== undefined && line !== "") return line;
  }
  return null;
}
