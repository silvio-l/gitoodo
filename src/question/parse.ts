import {
  type BlockKind,
  BLOCK_KINDS,
  FORMAT_VERSION,
  MAX_CONTEXT_LINES,
  MAX_QUESTIONS,
  MIN_OPTIONS,
  OPTION_KEYS,
  type OptionKey,
  type Question,
  type QuestionBlock,
  type QuestionOption,
} from "./types.ts";

// Mirrors crates/core/src/question.rs; the rules are in docs/question-format.md.

/** Most questions a tolerantly read block may carry (the strict format allows 4). */
const TOLERANT_MAX_QUESTIONS = 5;
const OPENING_RE = /^gitoodo:questions\s+v(\d+)\s+id="([A-Za-z0-9._-]{1,64})"\s+kind="([a-z]+)"$/;
const IDENTIFIER_RE = /^[A-Za-z0-9._-]+$/;
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const HEADER_RE = /^@([A-Za-z0-9._-]+)\s+\*\*(.+?)\*\*/;
const DEADLINE_RE = /^Deadline:\s*(\d{4}-\d{2}-\d{2})\s*$/;
const QUESTION_RE = /^\s*(\d+)\.\s+(\S.*)$/;
const KIND_SUFFIX_RE = /\s+\((yes\/no|multiple|text)\)\s*$/;
const OPTION_RE = /^\s*([a-d])\)\s+(\S.*)$/;
const RECOMMENDATION_RE = /^\s*Recommendation:\s*(\S.*)$/;
const DASH_RE = /\s[–-]\s/;
const WHITESPACE_RE = /\s/;

/**
 * Words that mean yes or no in the supported app languages (en, de, es, ar, hi, zh-Hans). Keep in
 * sync with `yes_no_word` and `explain_word` in crates/core/src/question.rs.
 */
export const YES_WORDS: readonly string[] = [
  "yes",
  "ja",
  "sí",
  "si",
  "نعم",
  "हाँ",
  "हां",
  "是",
  "好",
];
export const NO_WORDS: readonly string[] = ["no", "nein", "لا", "नहीं", "नही", "否", "不"];
export const EXPLAIN_WORDS: readonly string[] = [
  "explain",
  "erklären",
  "erklaeren",
  "explicar",
  "اشرح",
  "समझाएं",
  "解释",
];
/** Words that give an own answer to a choice ("none of these fits"); as `other_word` in question.rs. */
export const OTHER_WORDS: readonly string[] = [
  "other",
  "anders",
  "andere",
  "otro",
  "otra",
  "أخرى",
  "آخر",
  "अन्य",
  "其他",
];

const startsWithSpace = (text: string): boolean => WHITESPACE_RE.test(text.charAt(0));
const asciiLower = (text: string): string => text.replace(/[A-Z]/g, (c) => c.toLowerCase());

/** Lines like Rust `str::lines`: no trailing empty line. */
function linesOf(text: string): string[] {
  const parts = text.split("\n");
  if (parts[parts.length - 1] === "") parts.pop();
  return parts;
}

function fenceMarker(line: string): string | undefined {
  const trimmed = line.replace(/^ +/, "");
  if (line.length - trimmed.length > 3) return undefined;
  const marker = trimmed.charAt(0);
  if (marker !== "`" && marker !== "~") return undefined;
  let count = 0;
  while (trimmed.charAt(count) === marker) count += 1;
  return count >= 3 ? trimmed.slice(0, count) : undefined;
}

function closesFence(line: string, marker: string): boolean {
  const trimmed = line.replace(/^ +/, "");
  if (line.length - trimmed.length > 3 || !trimmed.startsWith(marker)) return false;
  const suffix = trimmed.slice(marker.length).replace(/[ \t]+$/, "");
  return suffix === marker.charAt(0).repeat(suffix.length);
}

/** Removes fenced code blocks, so quoted examples are never mistaken for real questions. */
export function stripFences(text: string): string {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  let result = "";
  let index = 0;
  while (index < lines.length) {
    const line = lines[index] ?? "";
    const marker = fenceMarker(line);
    if (marker !== undefined) {
      let end = index + 1;
      while (end < lines.length && !closesFence(lines[end] ?? "", marker)) end += 1;
      if (end < lines.length) {
        index = end + 1;
        continue;
      }
    }
    result += `${line}\n`;
    index += 1;
  }
  return result;
}

function isOptionKey(value: string): value is OptionKey {
  return (OPTION_KEYS as readonly string[]).includes(value);
}

function parseOption(key: string, rest: string): QuestionOption | undefined {
  if (!isOptionKey(key)) return undefined;
  const dash = DASH_RE.exec(rest);
  if (dash === null) return { key, label: rest.trim(), consequence: undefined };
  const label = rest.slice(0, dash.index).trim();
  const consequence = rest.slice(dash.index + dash[0].length).trim();
  if (label === "") return undefined;
  return { key, label, consequence: consequence === "" ? undefined : consequence };
}

function parseRecommendation(raw: string): string[] {
  const dash = DASH_RE.exec(raw);
  const list = dash === null ? raw : raw.slice(0, dash.index);
  return list
    .split(/[,\s]+/)
    .map((part) => part.trim().toLowerCase())
    .filter((part) => part !== "");
}

/** Parses the lines of one numbered question; `undefined` if anything is off. */
function parseQuestion(
  number: number,
  headline: string,
  body: readonly string[],
): Question | undefined {
  const suffix = KIND_SUFFIX_RE.exec(headline);
  const text = (suffix === null ? headline : headline.slice(0, suffix.index)).trim();
  if (text === "") return undefined;
  const marker = suffix?.[1];
  const kind =
    marker === "yes/no"
      ? "yesno"
      : marker === "multiple"
        ? "multiple"
        : marker === "text"
          ? "text"
          : "single";

  const options: QuestionOption[] = [];
  let recommended: string[] | undefined;
  for (const line of body) {
    const option = OPTION_RE.exec(line);
    if (option !== null) {
      const parsed = parseOption(option[1] ?? "", option[2] ?? "");
      if (parsed === undefined || recommended !== undefined) return undefined;
      options.push(parsed);
      continue;
    }
    const recommendation = RECOMMENDATION_RE.exec(line);
    if (recommendation === null || recommended !== undefined) return undefined;
    recommended = parseRecommendation(recommendation[1] ?? "");
    if (recommended.length === 0) return undefined;
  }
  const rec = recommended ?? [];

  if (kind === "text") {
    return options.length === 0 && rec.length === 0
      ? { number, kind, text, recommended: rec }
      : undefined;
  }
  if (kind === "yesno") {
    const valid =
      options.length === 0 && rec.length <= 1 && rec.every((r) => r === "yes" || r === "no");
    return valid ? { number, kind, text, recommended: rec } : undefined;
  }
  if (options.length < MIN_OPTIONS || options.length > OPTION_KEYS.length) return undefined;
  if (!options.every((option, index) => option.key === OPTION_KEYS[index])) return undefined;
  const keys = options.map((option) => option.key as string);
  const unique = new Set(rec).size === rec.length;
  if (!unique || !rec.every((r) => keys.includes(r)) || (kind === "single" && rec.length > 1))
    return undefined;
  return { number, kind, text, options, recommended: rec };
}

function parseBlockContent(id: string, kind: BlockKind, inner: string): QuestionBlock | undefined {
  const lines = inner
    .split("\n")
    .map((line) => line.trimEnd())
    .filter((line) => line.trim() !== "");

  let index = 0;
  let mention: string | undefined;
  let addressee: string | undefined;
  const header = HEADER_RE.exec(lines[0] ?? "");
  if (header !== null) {
    mention = header[1];
    addressee = header[2];
    index = 1;
  }

  const context: string[] = [];
  let deadline: string | undefined;
  while (index < lines.length && !QUESTION_RE.test(lines[index] ?? "")) {
    const line = (lines[index] ?? "").trim();
    const frist = DEADLINE_RE.exec(line);
    if (frist === null) context.push(line);
    else if (deadline === undefined) deadline = frist[1];
    else return undefined;
    index += 1;
  }
  if (context.length > MAX_CONTEXT_LINES) return undefined;

  const questions: Question[] = [];
  while (index < lines.length) {
    const head = QUESTION_RE.exec(lines[index] ?? "");
    if (head === null || Number(head[1]) !== questions.length + 1) return undefined;
    const body: string[] = [];
    index += 1;
    while (index < lines.length && !QUESTION_RE.test(lines[index] ?? "")) {
      body.push(lines[index] ?? "");
      index += 1;
    }
    const question = parseQuestion(questions.length + 1, (head[2] ?? "").trim(), body);
    if (question === undefined) return undefined;
    questions.push(question);
  }
  if (questions.length === 0 || questions.length > MAX_QUESTIONS) return undefined;

  return {
    version: FORMAT_VERSION,
    id,
    kind,
    origin: "strict",
    mention,
    addressee,
    context,
    deadline,
    questions,
  };
}

function identifier(value: string): boolean {
  return IDENTIFIER_RE.test(value);
}

function validDate(date: string): string | undefined {
  return DATE_RE.test(date) ? date : undefined;
}

function opening(marker: string): { id: string; kind: BlockKind } | undefined {
  const match = OPENING_RE.exec(marker);
  const kind = BLOCK_KINDS.find((candidate) => candidate === match?.[3]);
  const id = match?.[2];
  return match !== null &&
    Number(match[1]) === FORMAT_VERSION &&
    kind !== undefined &&
    id !== undefined
    ? { id, kind }
    : undefined;
}

function isQuestionsMarker(marker: string): boolean {
  if (!marker.startsWith("gitoodo:questions")) return false;
  const tail = marker.slice("gitoodo:questions".length);
  return tail === "" || startsWithSpace(tail);
}

/** The closing marker after `from`, if it is the next comment: end of that comment. */
function closingAfter(text: string, from: number): { close: number; end: number } | undefined {
  const close = text.indexOf("<!--", from);
  if (close < 0) return undefined;
  const inner = close + 4;
  const endAt = text.indexOf("-->", inner);
  if (endAt < 0) return undefined;
  return text.slice(inner, endAt).trim() === "/gitoodo:questions"
    ? { close, end: endAt + 3 }
    : undefined;
}

function outside(text: string, spans: [number, number][]): string {
  spans.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  let result = "";
  let copied = 0;
  for (const [start, end] of spans) {
    if (start > copied) result += `${text.slice(copied, start)}\n#\n`;
    copied = Math.max(copied, end);
  }
  return result + text.slice(copied);
}

// Tolerant reading: the rules are in docs/question-format.md ("Tolerant reading").

/** Strips one leading list bullet (`- `, `* `, `+ `); `**bold**` is not a bullet. */
function bulletFree(line: string): string {
  const trimmed = line.trimStart();
  for (const bullet of ["- ", "* ", "+ "]) {
    if (trimmed.startsWith(bullet)) return trimmed.slice(bullet.length).trimStart();
  }
  return trimmed;
}

function splitSeparator(text: string, tolerant: boolean): [string, string | undefined] {
  for (let index = 0; index < text.length; index += 1) {
    const c = text.charAt(index);
    const after = text.slice(index + 1);
    const dash =
      (c === "–" || c === "-" || (tolerant && c === "—")) &&
      index > 0 &&
      WHITESPACE_RE.test(text.charAt(index - 1)) &&
      startsWithSpace(after);
    const colon = tolerant && c === ":" && index > 0 && startsWithSpace(after);
    if (dash || colon) {
      const consequence = after.trim();
      return [text.slice(0, index).trim(), consequence === "" ? undefined : consequence];
    }
  }
  return [text.trim(), undefined];
}

const HEADLINE_RE = /^(?:#{1,6}\s+)?(\*\*)?(frage\s+)?(\d{1,3})([.):])(\*\*)?(\s.*)$/i;

/**
 * A question line: optional `#` heading, optional bold, optional `Frage`, one to three digits,
 * `.` or `)` (`:` only after `Frage`), matching bold close, whitespace and a non-empty text.
 */
function tolerantHeadline(line: string): [number, string] | undefined {
  const match = HEADLINE_RE.exec(line.trimStart());
  if (match === null) return undefined;
  if ((match[1] !== undefined) !== (match[5] !== undefined)) return undefined;
  if (match[4] === ":" && match[2] === undefined) return undefined;
  const rest = (match[6] ?? "").trim();
  return rest === "" ? undefined : [Number(match[3]), rest];
}

const OPTION_LINE_RE = /^(?:\*\*([a-hA-H])[.)]\*\*|\(([a-hA-H])\)|([a-hA-H])[.)])(\s.*)$/;

/** An option line `a)`, `a.`, `(a)`, `**a)**` (optionally bulleted); letters a to h. */
function tolerantOption(line: string): [string, string] | undefined {
  const match = OPTION_LINE_RE.exec(bulletFree(line));
  if (match === null) return undefined;
  const rest = (match[4] ?? "").trim();
  if (rest === "") return undefined;
  return [asciiLower(match[1] ?? match[2] ?? match[3] ?? ""), rest];
}

const RECOMMENDATION_KEYWORDS = [
  "empfehlung",
  "empfohlen",
  "vorschlag",
  "recommendation",
  "recommended",
] as const;

/** The text after a recommendation keyword (bulleted, bold) without the reason; else `undefined`. */
function tolerantRecommendation(line: string): string | undefined {
  const plain = bulletFree(line).replaceAll("*", "").trimStart();
  for (const keyword of RECOMMENDATION_KEYWORDS) {
    if (asciiLower(plain.slice(0, keyword.length)) !== keyword) continue;
    const rest = plain.slice(keyword.length);
    if (!(rest.startsWith(":") || startsWithSpace(rest))) continue;
    return splitSeparator(rest.replace(/^[:\s]+/, ""), true)[0];
  }
  return undefined;
}

/**
 * Recommendation keys: `b`, `ab`, `1c`, `c)`, `ja`, `yes`, `j`; a leading question number must
 * match. Unusable tokens are kept as they are so that the shape check rejects them.
 */
function recommendationValues(raw: string, number: number): string[] | undefined {
  let text = raw
    .toLowerCase()
    .trim()
    .replace(/^\(+/, "")
    .replace(/[).:]+$/, "")
    .trim();
  const digits = /^\d+/.exec(text)?.[0];
  if (digits !== undefined) {
    if (Number(digits) !== number) return undefined;
    text = text.slice(digits.length).replace(/^[:\s]+/, "");
  }
  const values: string[] = [];
  for (const part of text.split(/[,\s]+/)) {
    const token = part.replace(/^[().]+|[().]+$/g, "");
    if (token === "") continue;
    if (token === "j" || YES_WORDS.includes(token)) values.push("yes");
    else if (token === "n" || NO_WORDS.includes(token)) values.push("no");
    else {
      const letters = Array.from(token);
      const keys =
        letters.length <= 4 &&
        letters.every((c, i) => c >= "a" && c <= "h" && !letters.slice(0, i).includes(c));
      if (keys) values.push(...letters);
      else values.push(token);
    }
  }
  return values;
}

function usableRecommendation(values: readonly string[]): boolean {
  return values.length > 0 && values.every((v) => ["a", "b", "c", "d", "yes", "no"].includes(v));
}

function tolerantDeadline(line: string): string | undefined {
  const plain = bulletFree(line).replaceAll("*", "").trim();
  for (const keyword of ["deadline:", "frist:"]) {
    if (asciiLower(plain.slice(0, keyword.length)) === keyword)
      return validDate(plain.slice(keyword.length).trim());
  }
  return undefined;
}

/** A first line `@login ...`; the addressee is the text after `Frage an`, else the login. */
function tolerantHeader(line: string): [string, string] | undefined {
  const text = line.trimStart();
  if (!text.startsWith("@")) return undefined;
  const match = /^@(\S+)\s([^]*)$/.exec(text);
  const login = match?.[1] ?? "";
  if (match === null || !identifier(login)) return undefined;
  const rest = match[2] ?? "";
  const at = rest.indexOf("Frage an ");
  const bold = rest.trimStart();
  let after: string | undefined;
  if (at >= 0) after = rest.slice(at + 9).replace(/^\*+/, "");
  else if (bold.startsWith("**")) after = bold.slice(2);
  const name = after === undefined ? "" : (after.split(/[*(]/)[0] ?? "").trim();
  return [login, name === "" ? login : name];
}

type Kind = Question["kind"];

const SUFFIXES: readonly [string, Kind][] = [
  ["(ja/nein)", "yesno"],
  ["(sí/no)", "yesno"],
  ["(j/n)", "yesno"],
  ["(yes/no)", "yesno"],
  ["(multiple)", "multiple"],
  ["(mehrfach)", "multiple"],
  ["(mehrfachauswahl)", "multiple"],
  ["(text)", "text"],
  ["(freitext)", "text"],
];

function kindSuffix(headline: string): [string, Kind | undefined] {
  const lower = asciiLower(headline);
  for (const [suffix, kind] of SUFFIXES) {
    if (!lower.endsWith(suffix)) continue;
    const prefix = lower.slice(0, lower.length - suffix.length);
    if (prefix !== "" && WHITESPACE_RE.test(prefix.charAt(prefix.length - 1)))
      return [headline.slice(0, prefix.length).trim(), kind];
  }
  return [headline, undefined];
}

interface RawOption {
  readonly key: string;
  readonly label: string;
  readonly consequence: string | undefined;
}

/** Options (strictly in order, wrapped lines continue the option) and the first usable recommendation. */
function collectBody(
  number: number,
  body: readonly string[],
): { options: RawOption[]; recommended: string[] } | undefined {
  const raw: { key: string; text: string }[] = [];
  let recommended: string[] | undefined;
  let open = false;
  for (const line of body) {
    const option = tolerantOption(line);
    const recommendation = tolerantRecommendation(line);
    if (option !== undefined) {
      if (option[0] !== String.fromCharCode(97 + raw.length)) return undefined;
      raw.push({ key: option[0], text: option[1] });
      open = true;
    } else if (recommendation !== undefined) {
      const values = recommendationValues(recommendation, number);
      if (values !== undefined && recommended === undefined && usableRecommendation(values))
        recommended = values;
      open = false;
    } else if (open && startsWithSpace(line) && line.trim() !== "") {
      const last = raw[raw.length - 1];
      if (last !== undefined) last.text = `${last.text} ${line.trim()}`;
    } else {
      open = false;
    }
  }
  const options: RawOption[] = [];
  for (const { key, text } of raw) {
    const [label, consequence] = splitSeparator(text, true);
    if (label === "") return undefined;
    options.push({ key, label, consequence });
  }
  return { options, recommended: recommended ?? [] };
}

interface Inferred {
  readonly kind: Kind;
  readonly recommended: string[];
  readonly qualified: boolean;
}

/** Kind, recommendation and whether the shape marks this as a question (not just a numbered line). */
function inferKind(optionCount: number, recommended: string[]): Inferred | undefined {
  if (optionCount === 0) {
    if (recommended.length === 0) return { kind: "text", recommended, qualified: false };
    const only = recommended[0];
    if (recommended.length === 1 && (only === "yes" || only === "no"))
      return { kind: "yesno", recommended, qualified: true };
    return undefined;
  }
  if (optionCount === 1) return undefined;
  return { kind: recommended.length > 1 ? "multiple" : "single", recommended, qualified: true };
}

/** Whether options and recommendation fit the question kind. */
function validShape(kind: Kind, options: readonly RawOption[], recommended: string[]): boolean {
  if (kind === "text") return options.length === 0 && recommended.length === 0;
  if (kind === "yesno")
    return (
      options.length === 0 &&
      recommended.length <= 1 &&
      recommended.every((r) => r === "yes" || r === "no")
    );
  return (
    options.length >= MIN_OPTIONS &&
    options.length <= OPTION_KEYS.length &&
    (kind === "multiple" || recommended.length <= 1) &&
    recommended.every(
      (r, i) => !recommended.slice(0, i).includes(r) && options.some((o) => o.key === r),
    )
  );
}

function tolerantQuestion(
  number: number,
  headline: string,
  body: readonly string[],
): [Question, boolean] | undefined {
  const [text, suffix] = kindSuffix(headline);
  if (text === "") return undefined;
  const collected = collectBody(number, body);
  if (collected === undefined) return undefined;
  let inferred: Inferred | undefined;
  if (suffix === "text") inferred = { kind: "text", recommended: [], qualified: true };
  else if (suffix !== undefined)
    inferred = { kind: suffix, recommended: collected.recommended, qualified: true };
  else inferred = inferKind(collected.options.length, collected.recommended);
  if (inferred === undefined) return undefined;
  const { kind, recommended, qualified } = inferred;
  if (!validShape(kind, collected.options, recommended)) return undefined;
  if (kind === "single" || kind === "multiple") {
    const options = collected.options.flatMap((o) =>
      isOptionKey(o.key) ? [{ key: o.key, label: o.label, consequence: o.consequence }] : [],
    );
    return [{ number, kind, text, options, recommended }, qualified];
  }
  return [{ number, kind, text, recommended }, qualified];
}

/** Splits lines starting at question 1 into numbered questions; other numbers are body lines. */
function tolerantQuestions(lines: readonly string[]): [Question, boolean][] | undefined {
  const groups: { text: string; body: string[] }[] = [];
  for (const line of lines) {
    const head = tolerantHeadline(line);
    if (head?.[0] === groups.length + 1) {
      groups.push({ text: head[1], body: [] });
      continue;
    }
    const last = groups[groups.length - 1];
    if (last === undefined) return undefined;
    last.body.push(line);
  }
  if (groups.length === 0 || groups.length > TOLERANT_MAX_QUESTIONS) return undefined;
  const result: [Question, boolean][] = [];
  for (const [index, group] of groups.entries()) {
    const question = tolerantQuestion(index + 1, group.text, group.body);
    if (question === undefined) return undefined;
    result.push(question);
  }
  return result;
}

function parseTolerantContent(
  id: string,
  kind: BlockKind,
  inner: string,
): QuestionBlock | undefined {
  const lines = linesOf(inner)
    .map((line) => line.trimEnd())
    .filter((line) => line.trim() !== "");
  const first = lines.findIndex((line) => tolerantHeadline(line)?.[0] === 1);
  if (first < 0) return undefined;
  let head = lines.slice(0, first);
  let mention: string | undefined;
  let addressee: string | undefined;
  const header = tolerantHeader(head[0] ?? "");
  if (header !== undefined) {
    [mention, addressee] = header;
    head = head.slice(1);
  }
  const context: string[] = [];
  let deadline: string | undefined;
  for (const line of head) {
    const date = tolerantDeadline(line);
    if (date !== undefined) deadline ??= date;
    else if (context.length < MAX_CONTEXT_LINES) context.push(line.trim());
  }
  const parsed = tolerantQuestions(lines.slice(first));
  if (parsed === undefined) return undefined;
  return {
    version: FORMAT_VERSION,
    id,
    kind,
    origin: "tolerant",
    mention,
    addressee,
    context,
    deadline,
    questions: parsed.map(([question]) => question),
  };
}

function isQuestionLine(line: string): boolean {
  return (
    tolerantHeadline(line) !== undefined ||
    tolerantOption(line) !== undefined ||
    tolerantRecommendation(line) !== undefined
  );
}

/** A group runs over blank, question, option and recommendation lines and indented option wraps. */
function groupEnd(lines: readonly string[], start: number): number {
  let end = start + 1;
  let open = false;
  for (let index = end; index < lines.length; index += 1) {
    const line = lines[index] ?? "";
    if (line.trim() === "") open = false;
    else if (isQuestionLine(line)) {
      open = tolerantOption(line) !== undefined;
      end = index + 1;
    } else if (open && startsWithSpace(line)) end = index + 1;
    else break;
  }
  return end;
}

/** FNV-1a 64 over the normalised question texts: stable across polls, valid as a block id. */
function derivedId(questions: readonly Question[]): string {
  const joined = questions
    .map((q) =>
      q.text
        .toLowerCase()
        .split(/\s+/)
        .filter((part) => part !== "")
        .join(" "),
    )
    .join("\n");
  let hash = 0xcbf29ce484222325n;
  for (const byte of new TextEncoder().encode(joined)) {
    hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n);
  }
  return `u-${hash.toString(16).padStart(16, "0")}`;
}

function unmarkedBlock(lines: readonly string[]): QuestionBlock | undefined {
  const parsed = tolerantQuestions(lines);
  if (parsed === undefined) return undefined;
  const asked = parsed.every(([q]) => q.text.endsWith("?") || q.text.endsWith("？"));
  if (!asked || !parsed.some(([, qualified]) => qualified)) return undefined;
  const questions = parsed.map(([question]) => question);
  return {
    version: FORMAT_VERSION,
    id: derivedId(questions),
    kind: "worker",
    origin: "unmarked",
    mention: undefined,
    addressee: undefined,
    context: [],
    deadline: undefined,
    questions,
  };
}

/** Question lists in running text without markers. */
function unmarkedBlocks(text: string): QuestionBlock[] {
  const lines = linesOf(text).map((line) => line.trimEnd());
  const blocks: QuestionBlock[] = [];
  let index = 0;
  while (index < lines.length) {
    if (tolerantHeadline(lines[index] ?? "")?.[0] !== 1) {
      index += 1;
      continue;
    }
    const end = groupEnd(lines, index);
    const block = unmarkedBlock(lines.slice(index, end));
    if (block === undefined) {
      index += 1;
      continue;
    }
    if (!blocks.some((b) => b.id === block.id)) blocks.push(block);
    index = end;
  }
  return blocks;
}

/** Marked blocks (strict, else tolerant) and the text outside all marker regions. */
function markedBlocks(text: string): { blocks: QuestionBlock[]; rest: string } {
  const blocks: QuestionBlock[] = [];
  const spans: [number, number][] = [];
  let cursor = 0;
  for (;;) {
    const start = text.indexOf("<!--", cursor);
    if (start < 0) break;
    const content = start + 4;
    const endAt = text.indexOf("-->", content);
    if (endAt < 0) break;
    cursor = content;
    const raw = text.slice(content, endAt);
    // A later opening can still be valid when an earlier comment is broken.
    if (raw.includes("<!--")) continue;
    const marker = raw.trim();
    cursor = endAt + 3;
    if (!isQuestionsMarker(marker)) continue;
    const closing = closingAfter(text, cursor);
    if (closing === undefined) {
      spans.push([start, text.length]);
      continue;
    }
    spans.push([start, closing.end]);
    const open = opening(marker);
    if (open !== undefined && !blocks.some((block) => block.id === open.id)) {
      const inner = text.slice(cursor, closing.close);
      const { id, kind } = open;
      const block = parseBlockContent(id, kind, inner) ?? parseTolerantContent(id, kind, inner);
      if (block !== undefined) blocks.push(block);
    }
    cursor = closing.end;
  }
  return { blocks, rest: outside(text, spans) };
}

/**
 * Finds cards in comment order: strict blocks, tolerantly read marked blocks, then unmarked
 * question lists. Invalid cards are ignored independently; the first occurrence of an id wins.
 */
export function parseQuestions(body: string): QuestionBlock[] {
  const { blocks, rest } = markedBlocks(stripFences(body));
  for (const block of unmarkedBlocks(rest)) {
    if (!blocks.some((b) => b.id === block.id)) blocks.push(block);
  }
  return blocks;
}
