// Answer logic of the question card: the user's selection, recommendations, chips and the
// core payload. The question shape comes from the parser (docs/question-format.md).

import type { CoreAnswer } from "../../core/types";
import { t } from "../../i18n";
import {
  OPTION_KEYS,
  type AnswerEntry,
  type AnswerValue,
  type OptionKey,
  type Question,
  type QuestionBlock,
} from "../../question/types";

/** Current answer per question number; unanswered questions are missing. */
export type Selection = Readonly<Record<number, AnswerValue>>;

/** Longest text shown inside a chip before it is cut with an ellipsis. */
const CHIP_TEXT_MAX = 14;

function isOptionKey(value: string): value is OptionKey {
  return (OPTION_KEYS as readonly string[]).includes(value);
}

/** The recommended answer of one question, or `undefined` if it has none (text never has one). */
function recommendedValue(question: Question): AnswerValue | undefined {
  switch (question.kind) {
    case "single":
    case "multiple": {
      const known = new Set<string>(question.options.map((option) => option.key));
      const keys = question.recommended.filter(isOptionKey).filter((key) => known.has(key));
      const chosen = question.kind === "single" ? keys.slice(0, 1) : [...new Set(keys)].sort();
      return chosen.length === 0 ? undefined : { kind: "choice", keys: chosen };
    }
    case "yesno": {
      const first = question.recommended[0];
      return first === "yes" || first === "no" ? { kind: "yesno", value: first } : undefined;
    }
    case "text":
      return undefined;
  }
}

/** True if the option key (or `yes`/`no`) is the recommendation of the question. */
export function isRecommended(question: Question, key: string): boolean {
  const value = recommendedValue(question);
  if (value === undefined) return false;
  if (value.kind === "choice") return (value.keys as readonly string[]).includes(key);
  return value.kind === "yesno" && value.value === key;
}

/** True if at least one question of the block carries a usable recommendation. */
export function hasRecommendations(block: QuestionBlock): boolean {
  return block.questions.some((question) => recommendedValue(question) !== undefined);
}

/**
 * "Empfehlungen übernehmen": every question with a recommendation gets it; questions without
 * one (text, or no `Empfehlung:` line) keep what the user already entered.
 */
export function applyRecommendations(block: QuestionBlock, current: Selection): Selection {
  const next: Record<number, AnswerValue> = { ...current };
  for (const question of block.questions) {
    const value = recommendedValue(question);
    if (value !== undefined) next[question.number] = value;
  }
  return next;
}

/** Copy of the selection with one answer set, or removed when `value` is undefined. */
function withValue(current: Selection, number: number, value: AnswerValue | undefined): Selection {
  const next: Record<number, AnswerValue> = {};
  for (const [n, v] of Object.entries(current)) {
    if (Number(n) !== number) next[Number(n)] = v;
  }
  if (value !== undefined) next[number] = value;
  return next;
}

/**
 * Clicking an option. A plain click on a single choice replaces the answer; with `add` (the
 * "choose several" mode or a Cmd/Ctrl-click) it toggles the key, so a single choice can carry
 * several keys (docs/question-format.md). Multiple choice always toggles. An empty choice is removed.
 * Single-choice keys keep the order they were picked in, so `keepFirstOption` can return to the
 * first pick; chips and the posted answer sort them.
 */
export function toggleOption(
  question: Question,
  current: Selection,
  key: OptionKey,
  add = false,
): Selection {
  if (question.kind !== "single" && question.kind !== "multiple") return current;
  if (question.kind === "single" && !add)
    return withValue(current, question.number, { kind: "choice", keys: [key] });
  const previous = current[question.number];
  const keys = previous?.kind === "choice" ? previous.keys : [];
  const toggled = keys.includes(key) ? keys.filter((k) => k !== key) : [...keys, key];
  const ordered = question.kind === "multiple" ? [...toggled].sort() : toggled;
  return withValue(
    current,
    question.number,
    ordered.length === 0 ? undefined : { kind: "choice", keys: ordered },
  );
}

/** Number of option keys currently chosen for the question. */
export function chosenCount(question: Question, current: Selection): number {
  const value = current[question.number];
  return value?.kind === "choice" ? value.keys.length : 0;
}

/** Leaving "choose several" on a single choice: only the first picked option stays. */
export function keepFirstOption(question: Question, current: Selection): Selection {
  const value = current[question.number];
  if (question.kind !== "single" || value?.kind !== "choice" || value.keys.length <= 1)
    return current;
  return withValue(current, question.number, { kind: "choice", keys: value.keys.slice(0, 1) });
}

export function setYesNo(question: Question, current: Selection, value: "yes" | "no"): Selection {
  return { ...current, [question.number]: { kind: "yesno", value } };
}

export function setText(question: Question, current: Selection, text: string): Selection {
  return withValue(
    current,
    question.number,
    text.trim() === "" ? undefined : { kind: "text", text },
  );
}

/**
 * "Bitte genauer erklären": `on` sends the question back for a better explanation (replacing any
 * answer to it), `off` removes the request. `note` says what is unclear and may be empty.
 */
export function setExplain(
  question: Question,
  current: Selection,
  on: boolean,
  note = "",
): Selection {
  return withValue(current, question.number, on ? { kind: "explain", note } : undefined);
}

/** True if the question is currently sent back for a better explanation. */
export function isExplaining(question: Question, current: Selection): boolean {
  return current[question.number]?.kind === "explain";
}

/**
 * "None of these fits": `on` answers a single or multiple choice with the human's own text instead
 * of the options (replacing any chosen option), `off` removes it. An empty text stays in the
 * selection, so the field remains open, but is not sent.
 */
export function setOther(
  question: Question,
  current: Selection,
  on: boolean,
  text = "",
): Selection {
  if (question.kind !== "single" && question.kind !== "multiple") return current;
  return withValue(current, question.number, on ? { kind: "other", text } : undefined);
}

/** True if the question is currently answered with an own text ("None of these fits"). */
export function isOther(question: Question, current: Selection): boolean {
  return current[question.number]?.kind === "other";
}

/** The answered questions of the block in question order; values that do not fit are dropped. */
export function answerEntries(block: QuestionBlock, selection: Selection): AnswerEntry[] {
  const entries: AnswerEntry[] = [];
  for (const question of block.questions) {
    const value = selection[question.number];
    if (value === undefined) continue;
    const fits =
      (value.kind === "choice" &&
        (question.kind === "single" || question.kind === "multiple") &&
        value.keys.length > 0) ||
      (value.kind === "yesno" && question.kind === "yesno") ||
      (value.kind === "text" && question.kind === "text" && value.text.trim() !== "") ||
      (value.kind === "other" &&
        (question.kind === "single" || question.kind === "multiple") &&
        value.text.trim() !== "") ||
      value.kind === "explain";
    if (fits) entries.push({ number: question.number, value });
  }
  return entries;
}

/** Numbers of the block's questions without a valid answer yet, in question order. */
export function unansweredNumbers(block: QuestionBlock, entries: readonly AnswerEntry[]): number[] {
  const answered = new Set(entries.map((e) => e.number));
  return block.questions.map((q) => q.number).filter((n) => !answered.has(n));
}

/** A chip's word for a yes/no answer, an explain request or an own answer, in the reader's language. */
export type ChipWord = (word: "yes" | "no" | "explain" | "other") => string;

const CHIP_KEYS = {
  yes: "detail.yes",
  no: "detail.no",
  explain: "detail.chipExplain",
  other: "detail.chipOther",
} as const;

/** The chip words of the app's language: the yes/no buttons' labels, a short "explain" and "own answer". */
export const chipWord: ChipWord = (word) => t(CHIP_KEYS[word]);

/**
 * Footer chips that mirror the answer line of the comment: `1b`, `3ac`, `2 yes`, `1 explain`,
 * `4 "short…"`. The words come from `word`, so the chip reads "2 Ja" in German while the posted
 * answer line keeps its fixed tokens.
 */
export function answerChips(entries: readonly AnswerEntry[], word: ChipWord = (w) => w): string[] {
  return entries.map(({ number, value }) => {
    const n = String(number);
    switch (value.kind) {
      case "choice":
        return `${n}${[...value.keys].sort().join("")}`;
      case "yesno":
        return `${n} ${word(value.value)}`;
      case "text": {
        const text = value.text.trim().replace(/\s+/g, " ");
        const short =
          text.length > CHIP_TEXT_MAX ? `${text.slice(0, CHIP_TEXT_MAX).trimEnd()}…` : text;
        return `${n} "${short}"`;
      }
      case "explain":
        return `${n} ${word("explain")}`;
      case "other":
        return `${n} ${word("other")}`;
    }
  });
}

/** Payload of the `answer_question` command (crates/core/src/answer.rs `Answer`). */
export function toCoreAnswers(entries: readonly AnswerEntry[]): CoreAnswer[] {
  return entries.map(({ number, value }) => {
    switch (value.kind) {
      case "choice":
        return { kind: "choice", number, keys: [...value.keys].sort() };
      case "yesno":
        return { kind: "yesno", number, yes: value.value === "yes" };
      case "text":
        return { kind: "text", number, text: value.text.trim() };
      case "explain": {
        const note = value.note.trim();
        return note === "" ? { kind: "explain", number } : { kind: "explain", number, note };
      }
      case "other":
        return { kind: "other", number, text: value.text.trim() };
    }
  });
}

/** The card the detail view answers: the newest one of the issue, if any parsed. */
export function currentBlock(blocks: readonly QuestionBlock[]): QuestionBlock | undefined {
  return blocks.at(-1);
}
