import { EXPLAIN_WORDS, NO_WORDS, OTHER_WORDS, YES_WORDS, stripFences } from "./parse.ts";
import {
  FORMAT_VERSION,
  OPTION_KEYS,
  type AnswerEntry,
  type AnswerValue,
  type OptionKey,
  type ParsedAnswer,
  type Question,
  type QuestionBlock,
} from "./types.ts";

export type BuildResult =
  { readonly ok: true; readonly body: string } | { readonly ok: false; readonly error: string };

const ANSWER_RE =
  /<!--\s*gitoodo:answer\s+v(\d+)\s+id="([A-Za-z0-9._-]{1,64})"\s*-->[ \t]*\n?([^\n]*)(?:\n([^]*))?/;
const ENTRY_RE =
  /(\d+)(?:([a-d]+)|[ \t]+("(?:[^"\\]|\\.)*")|[ \t]+([^\s"]+)(?:[ \t]+("(?:[^"\\]|\\.)*"))?)(?=\s|$)/iy;

/** Keyword the app writes for an explanation request (docs/question-format.md "Explanation requests"). */
const EXPLAIN = "explain";
/** Keyword the app writes for an own answer to a choice (docs/question-format.md "Own answers"). */
const OTHER = "other";

/** `true`/`false` for a yes/no word of any app language, `undefined` for anything else. */
function yesNoWord(word: string): boolean | undefined {
  const lower = word.toLowerCase();
  if (YES_WORDS.includes(lower)) return true;
  return NO_WORDS.includes(lower) ? false : undefined;
}

function explainWord(word: string): boolean {
  return EXPLAIN_WORDS.includes(word.toLowerCase());
}

function otherWord(word: string): boolean {
  return OTHER_WORDS.includes(word.toLowerCase());
}

function isOptionKey(value: string): value is OptionKey {
  return (OPTION_KEYS as readonly string[]).includes(value);
}

function validate(question: Question, value: AnswerValue): string | undefined {
  const label = `question ${String(question.number)}`;
  // Any question can be sent back for a better explanation.
  if (value.kind === "explain") return undefined;
  if (value.kind === "other")
    return (question.kind === "single" || question.kind === "multiple") && value.text.trim() !== ""
      ? undefined
      : `${label} expects a choice and a non-empty own answer`;
  switch (question.kind) {
    case "single":
    case "multiple": {
      if (value.kind !== "choice") return `${label} expects an option key`;
      const known = question.options.map((option) => option.key as string);
      if (value.keys.length === 0 || new Set(value.keys).size !== value.keys.length)
        return `${label} needs unique keys`;
      // A single choice may carry several keys when the human combines options.
      return value.keys.every((key) => known.includes(key))
        ? undefined
        : `${label} has an unknown option`;
    }
    case "yesno":
      return value.kind === "yesno" ? undefined : `${label} expects yes or no`;
    case "text":
      return value.kind === "text" && value.text.trim() !== ""
        ? undefined
        : `${label} expects a non-empty text`;
  }
}

function formatValue(entry: AnswerEntry): string {
  const { number, value } = entry;
  switch (value.kind) {
    case "choice":
      return `${String(number)}${[...value.keys].sort().join("")}`;
    case "yesno":
      return `${String(number)} ${value.value}`;
    case "text":
      return `${String(number)} ${JSON.stringify(value.text.trim())}`;
    case "explain": {
      const note = value.note.trim();
      return note === ""
        ? `${String(number)} ${EXPLAIN}`
        : `${String(number)} ${EXPLAIN} ${JSON.stringify(note)}`;
    }
    case "other":
      return `${String(number)} ${OTHER} ${JSON.stringify(value.text.trim())}`;
  }
}

/**
 * Builds the comment body that answers a block: marker line, answer line (`1b 2 yes 3ac 4 "text"`),
 * then the optional free text. Unanswered questions are simply left out.
 */
export function buildAnswer(
  block: QuestionBlock,
  entries: readonly AnswerEntry[],
  freeText = "",
): BuildResult {
  if (entries.length === 0) return { ok: false, error: "at least one answer is required" };
  const seen = new Set<number>();
  for (const entry of entries) {
    const question = block.questions.find((q) => q.number === entry.number);
    if (question === undefined)
      return { ok: false, error: `question ${String(entry.number)} does not exist` };
    if (seen.has(entry.number))
      return { ok: false, error: `question ${String(entry.number)} answered twice` };
    seen.add(entry.number);
    const problem = validate(question, entry.value);
    if (problem !== undefined) return { ok: false, error: problem };
  }
  const line = [...entries]
    .sort((a, b) => a.number - b.number)
    .map(formatValue)
    .join(" ");
  const marker = `<!-- gitoodo:answer v${String(FORMAT_VERSION)} id="${block.id}" -->`;
  const extra = freeText.trim();
  return { ok: true, body: extra === "" ? `${marker}\n${line}` : `${marker}\n${line}\n\n${extra}` };
}

/** The value of a JSON string literal; `undefined` if `literal` is not one. */
function jsonString(literal: string): string | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(literal);
  } catch {
    return undefined;
  }
  return typeof parsed === "string" ? parsed : undefined;
}

function parseEntries(line: string): AnswerEntry[] | undefined {
  const entries: AnswerEntry[] = [];
  let position = 0;
  for (;;) {
    while (/\s/.test(line.charAt(position))) position += 1;
    if (position >= line.length) break;
    ENTRY_RE.lastIndex = position;
    const match = ENTRY_RE.exec(line);
    if (match === null) return undefined;
    position = ENTRY_RE.lastIndex;
    const number = Number(match[1]);
    if (entries.some((entry) => entry.number === number)) return undefined;
    let value: AnswerValue;
    const word = match[4];
    if (word !== undefined) {
      if (explainWord(word)) {
        const note = match[5] === undefined ? "" : jsonString(match[5]);
        if (note === undefined) return undefined;
        value = { kind: "explain", note: note.trim() };
      } else if (otherWord(word)) {
        const text = match[5] === undefined ? undefined : jsonString(match[5]);
        if (text === undefined) return undefined;
        value = { kind: "other", text };
      } else {
        const yes = yesNoWord(word);
        if (yes === undefined || match[5] !== undefined) return undefined;
        value = { kind: "yesno", value: yes ? "yes" : "no" };
      }
    } else if (match[2] !== undefined) {
      const keys = match[2].toLowerCase().split("");
      if (!keys.every(isOptionKey) || new Set(keys).size !== keys.length) return undefined;
      value = { kind: "choice", keys };
    } else {
      const text = jsonString(match[3] ?? "");
      if (text === undefined) return undefined;
      value = { kind: "text", text };
    }
    entries.push({ number, value });
  }
  return entries.length === 0 ? undefined : entries;
}

/** Parses an answer comment written by `buildAnswer`; `undefined` if it is not one (never throws). */
export function parseAnswer(comment: string): ParsedAnswer | undefined {
  const match = ANSWER_RE.exec(stripFences(comment));
  if (match === null || Number(match[1]) !== FORMAT_VERSION) return undefined;
  const entries = parseEntries(match[3] ?? "");
  if (entries === undefined) return undefined;
  return { blockId: match[2] ?? "", entries, freeText: (match[4] ?? "").trim() };
}

/**
 * True if one of the given comments (bodies posted after the question) answers the block.
 * Callers pass only comments that come after the question was asked.
 */
export function isAnswered(blockId: string, comments: readonly string[]): boolean {
  return comments.some((comment) => parseAnswer(comment)?.blockId === blockId);
}

/** The block id of a marker-format answer comment (`buildAnswer`); `undefined` if it is not one. */
export function markerAnswerId(comment: string): string | undefined {
  return parseAnswer(comment)?.blockId;
}

// Plain replies: the rules are in docs/question-format.md ("Tolerant reading"); mirrors answer.rs.

const SEPARATOR_RE = /[\s,;]/;

/** Length of a quoted JSON string at the start of `text`, including both quotes. */
function quotedLength(text: string): number | undefined {
  if (!text.startsWith('"')) return undefined;
  for (let index = 1; index < text.length; index += 1) {
    const c = text.charAt(index);
    if (c === "\\") index += 1;
    else if (c === '"') return index + 1;
  }
  return undefined;
}

/**
 * The value after the number: `yes`/`no` or `explain` words of any language (`explain` with an
 * optional quoted note), an `other` word with its quoted text, a quoted text or keys (`bc`), plus
 * the unread rest.
 */
function plainValue(text: string): [AnswerValue, string] | undefined {
  const wordLength = /^[^\s,;."]*/.exec(text)?.[0].length ?? 0;
  const word = text.slice(0, wordLength);
  if (explainWord(word)) {
    const rest = text.slice(wordLength);
    const spaced = rest.trimStart();
    const length = rest.length > spaced.length ? quotedLength(spaced) : undefined;
    if (length === undefined) return [{ kind: "explain", note: "" }, rest];
    const note = jsonString(spaced.slice(0, length));
    return note === undefined
      ? undefined
      : [{ kind: "explain", note: note.trim() }, spaced.slice(length)];
  }
  if (otherWord(word)) {
    const rest = text.slice(wordLength);
    const spaced = rest.trimStart();
    const length = rest.length > spaced.length ? quotedLength(spaced) : undefined;
    if (length === undefined) return undefined;
    const own = jsonString(spaced.slice(0, length));
    return own === undefined ? undefined : [{ kind: "other", text: own }, spaced.slice(length)];
  }
  const yes = yesNoWord(word);
  if (yes !== undefined)
    return [{ kind: "yesno", value: yes ? "yes" : "no" }, text.slice(wordLength)];
  const length = quotedLength(text);
  if (length !== undefined) {
    const parsed = jsonString(text.slice(0, length));
    return parsed === undefined ? undefined : [{ kind: "text", text: parsed }, text.slice(length)];
  }
  const letters = /^[a-dA-D]*/.exec(text)?.[0] ?? "";
  const keys = letters.toLowerCase().split("").filter(isOptionKey);
  if (keys.length === 0 || new Set(keys).size !== keys.length) return undefined;
  return [{ kind: "choice", keys }, text.slice(letters.length)];
}

function plainEntry(text: string): [AnswerEntry, string] | undefined {
  const digits = /^\d*/.exec(text)?.[0] ?? "";
  if (digits.length < 1 || digits.length > 3) return undefined;
  const after = text.slice(digits.length);
  const value = plainValue((after.startsWith(":") ? after.slice(1) : after).trimStart());
  if (value === undefined) return undefined;
  const [parsed, tail] = value;
  const first = tail.charAt(0);
  if (first !== "" && !WHITESPACE.test(first) && ![",", ";", "."].includes(first)) return undefined;
  return [{ number: Number(digits), value: parsed }, tail];
}

const WHITESPACE = /\s/;

function parseTolerantEntries(line: string): AnswerEntry[] | undefined {
  const skip = (text: string): string => {
    let index = 0;
    while (index < text.length && SEPARATOR_RE.test(text.charAt(index))) index += 1;
    return text.slice(index);
  };
  const entries: AnswerEntry[] = [];
  let rest = skip(line);
  while (rest !== "") {
    const entry = plainEntry(rest);
    if (entry === undefined) return undefined;
    if (entries.some((e) => e.number === entry[0].number)) return undefined;
    entries.push(entry[0]);
    rest = skip(entry[1].startsWith(".") ? entry[1].slice(1) : entry[1]);
  }
  return entries.length === 0 ? undefined : entries;
}

/**
 * Reads a plain human reply (`1c`, `1 yes, 2: b`, `3 "text"`) as answers to `block`. Only the first
 * line that is not quoted counts, every entry must fit its question, and comments carrying an
 * answer marker are never plain answers.
 */
export function parsePlainAnswer(
  comment: string,
  block: QuestionBlock,
): readonly AnswerEntry[] | undefined {
  if (comment.includes("gitoodo:answer")) return undefined;
  const line = stripFences(comment)
    .split("\n")
    .map((l) => l.trim())
    .find((l) => l !== "" && !l.startsWith(">"));
  if (line === undefined) return undefined;
  const entries = parseTolerantEntries(line);
  if (entries === undefined) return undefined;
  const fits = entries.every((entry) => {
    const question = block.questions.find((q) => q.number === entry.number);
    return question !== undefined && validate(question, entry.value) === undefined;
  });
  return fits ? entries : undefined;
}
