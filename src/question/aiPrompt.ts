// "Mit KI klären": builds the prompt a human pastes into any browser AI to clarify a question
// card (#155). Pure: no clipboard, no network. The issue text is untrusted data: it is fenced,
// marked as data only, and stripped of anything that looks like a token or credential. The
// split into `instructions` and `context` lets later AI features reuse the same context.

import type { AiConfig, Comment } from "../core/types";
import { ENDONYMS, LANGS, matchLang, type Lang } from "../i18n";
import { ANSWER_LANGUAGE_NAMES, LANGUAGE_NAMES, STOPWORDS } from "../i18n/aiPrompt";
import { QUESTION_PROMPT, type PromptTexts } from "../core/builtinPrompts";
import type { Question, QuestionBlock } from "./types";

// ---------------------------------------------------------------------------------------------
// Sanitising

const REDACTED = "[REDACTED]";

/** Patterns whose whole match is a secret. */
const SECRET_PATTERNS: readonly RegExp[] = [
  /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)/g,
  /\bgh[pousr]_[A-Za-z0-9]{20,}/g,
  /\bgithub_pat_[A-Za-z0-9_]{20,}/g,
  /\bglpat-[A-Za-z0-9_-]{20,}/g,
  /\bgl(?:ptt|dt|rt|cbt|imt|oas|soat|ft)-[A-Za-z0-9_-]{20,}/g,
  /\bxox[abeprs]-[A-Za-z0-9-]{10,}/g,
  /\bAKIA[0-9A-Z]{16}\b/g,
  /\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g,
  /\bhttps:\/\/hooks\.slack\.com\/[^\s)>"']+/g,
  // Gitea/Forgejo tokens are 40 hex characters (this also hides full commit hashes).
  /\b[0-9a-fA-F]{40}\b/g,
];

/**
 * Removes everything that looks like a token, password or private key from `text`. The rest of
 * the text stays unchanged, so the AI keeps the context.
 */
export function sanitizeSecrets(text: string): string {
  let out = text;
  for (const pattern of SECRET_PATTERNS) out = out.replace(pattern, REDACTED);
  // Authorization headers and bearer/basic credentials keep the scheme name.
  out = out.replace(
    /\b(Authorization\s*:\s*)(?:(Bearer|Basic|token)\s+)?[^\s"'`]+/gi,
    (_m, head: string, scheme?: string) =>
      scheme === undefined ? `${head}${REDACTED}` : `${head}${scheme} ${REDACTED}`,
  );
  out = out.replace(/\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{12,}/g, `$1 ${REDACTED}`);
  // key=value / key: value for secret-like names keeps the name.
  out = out.replace(
    /\b((?:[A-Za-z0-9]+[_-])*(?:password|passwd|pwd|secret|token|api[_-]?key|apikey|private[_-]?key|client[_-]?secret|webhook[_-]?url))(["']?\s*[:=]\s*)(["']?)([^\s"'`,;]{3,})\3/gi,
    (_m, name: string, sep: string, quote: string) => `${name}${sep}${quote}${REDACTED}${quote}`,
  );
  // Credentials inside URLs: scheme://user:pass@host.
  out = out.replace(/\b([a-z][a-z0-9+.-]*:\/\/)[^\s/@:]+:[^\s/@]*@/gi, `$1${REDACTED}@`);
  return out;
}

// ---------------------------------------------------------------------------------------------
// Language

/** The language the AI is asked to answer in; instructions are always English. */
export interface PromptLanguage {
  readonly name: string;
}

/** Removes markup that says nothing about the language (comments, code, URLs, card keywords). */
function prose(text: string): string {
  return text
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/`[^`\n]*`/g, " ")
    .replace(/\bhttps?:\/\/\S+/g, " ")
    .replace(
      /\((?:multiple|mehrfach|yes\/no|ja\/nein|text)\)|\b(?:Recommendation|Empfehlung|Deadline|Frist):|\bFrage an\b/g,
      " ",
    );
}

/** Best guess which supported language `text` is written in; `undefined` if unclear. */
export function detectTextLanguage(text: string): Lang | undefined {
  const clean = prose(text);
  const scripts: readonly [Lang, RegExp][] = [
    ["zh-Hans", /\p{Script=Han}/gu],
    ["hi", /\p{Script=Devanagari}/gu],
    ["ar", /\p{Script=Arabic}/gu],
  ];
  const latin = (clean.match(/\p{Script=Latin}/gu) ?? []).length;
  for (const [language, pattern] of scripts) {
    const count = (clean.match(pattern) ?? []).length;
    // Han characters carry a word each; the other scripts are letters like Latin.
    if (count > 0 && count * (language === "zh-Hans" ? 3 : 1) >= latin) return language;
  }
  const words = clean.toLowerCase().match(/\p{L}+/gu) ?? [];
  let best: Lang | undefined;
  let bestScore = 0;
  let tie = false;
  for (const language of ["de", "en", "es"] as const) {
    const list = STOPWORDS[language];
    const score = words.filter((w) => list.includes(w)).length;
    if (score > bestScore) {
      best = language;
      bestScore = score;
      tie = false;
    } else if (score === bestScore && score > 0) {
      tie = true;
    }
  }
  return tie || bestScore < 2 ? undefined : best;
}

/** A free language name as one short, harmless line. */
function cleanLanguageName(name: string): string {
  return sanitizeSecrets(name)
    .replace(/[\p{Cc}\p{Cf}`<>{}[\]]/gu, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 40)
    .trim();
}

/**
 * Resolves the AI language setting: the app language (default), the language of the issue
 * (`issueText`; falls back to the app language when it cannot be told) or a free language. A
 * known free language uses its English name; any other is passed through as an answer language.
 */
export function resolveAiLanguage(
  config: AiConfig | undefined,
  appLang: Lang,
  issueText: string,
): PromptLanguage {
  const own = (language: Lang): PromptLanguage => ({
    name: ANSWER_LANGUAGE_NAMES[language],
  });
  if (config?.language === "issue") return own(detectTextLanguage(issueText) ?? appLang);
  if (config?.language === "custom") {
    const name = cleanLanguageName(config.custom_language);
    if (name === "") return own(appLang);
    const known =
      LANGUAGE_NAMES[name.toLowerCase()] ??
      matchLang(name) ??
      LANGS.find((l) => ENDONYMS[l].toLowerCase() === name.toLowerCase());
    return known === undefined ? { name } : own(known);
  }
  return own(appLang);
}

// ---------------------------------------------------------------------------------------------
// Assembly

/** What the prompt is built from: one question issue as the card shows it. */
export interface AiPromptSource {
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  readonly body: string;
  /** All comments, oldest first (or the snapshot's latest ones if loading them failed). */
  readonly comments: readonly Pick<Comment, "author" | "body" | "created_at">[];
  /** The open question block; `undefined` for an issue without a parsable card. */
  readonly block: QuestionBlock | undefined;
  /** A task for the human (no question block): the prompt helps doing it, not deciding. */
  readonly task?: boolean;
}

/** The two parts of the prompt; `context` holds only fenced, sanitised issue data. */
interface AiContext {
  readonly instructions: string;
  readonly context: string;
}

function kindLabel(question: Question, texts: PromptTexts): string {
  switch (question.kind) {
    case "single":
      return texts.single;
    case "multiple":
      return texts.multiple;
    case "yesno":
      return texts.yesno;
    case "text":
      return texts.text;
  }
}

function questionLines(question: Question, texts: PromptTexts): string[] {
  const lines = [`${String(question.number)}. ${question.text} (${kindLabel(question, texts)})`];
  if (question.kind === "single" || question.kind === "multiple") {
    for (const option of question.options) {
      const consequence = option.consequence === undefined ? "" : ` – ${option.consequence}`;
      lines.push(`   ${option.key}) ${option.label}${consequence}`);
    }
  }
  const recommended =
    question.recommended.length > 0 ? question.recommended.join(", ") : texts.noRecommendation;
  lines.push(`   ${texts.recommendation}: ${recommended}`);
  return lines;
}

/** Text of all issue data the prompt carries, before fencing. */
function issueData(source: AiPromptSource, texts: PromptTexts): string {
  const parts: string[] = [
    `# ${source.repo}#${String(source.number)}: ${source.title}`,
    source.url,
  ];
  parts.push("", `## ${texts.card}`);
  if (source.block === undefined) {
    parts.push(source.task === true ? texts.noCardTask : texts.noCard);
  } else {
    parts.push(...source.block.context);
    for (const question of source.block.questions) parts.push(...questionLines(question, texts));
  }
  parts.push(
    "",
    `## ${texts.issueText}`,
    source.body.trim() === "" ? texts.emptyBody : source.body.trim(),
  );
  parts.push("", `## ${texts.comments}`);
  if (source.comments.length === 0) parts.push(texts.noComments);
  for (const comment of source.comments) {
    parts.push("", `### ${comment.author} · ${comment.created_at}`, comment.body.trim());
  }
  return parts.join("\n");
}

/** A backtick fence longer than any backtick run inside `text` (at least four). */
export function fenceFor(text: string): string {
  const longest = Math.max(0, ...(text.match(/`+/g) ?? []).map((run) => run.length));
  return "`".repeat(Math.max(4, longest + 1));
}

/** English prompt parts with the resolved answer language. */
function buildAiContext(source: AiPromptSource, language: PromptLanguage): AiContext {
  const texts = QUESTION_PROMPT;
  const task = source.block === undefined && source.task === true;
  const instructions = [
    task ? texts.taskIntro : texts.intro,
    texts.noRepo,
    texts.language.replaceAll("{language}", language.name),
    "",
    `## ${texts.answerHead}`,
    task ? texts.answerTask : source.block === undefined ? texts.answerFree : texts.answerBlock,
  ].join("\n");
  const data = sanitizeSecrets(issueData(source, texts));
  const fence = fenceFor(data);
  const context = [
    `## ${texts.dataHead}`,
    texts.untrusted,
    "",
    `${fence}text untrusted-issue-data`,
    data,
    fence,
  ].join("\n");
  return { instructions, context };
}

/** The complete prompt to copy: instructions first, the fenced issue data last. */
export function buildAiPrompt(source: AiPromptSource, language: PromptLanguage): string {
  const { instructions, context } = buildAiContext(source, language);
  return `${instructions}\n\n${context}\n`;
}

/** Text the issue language is detected from: title, body and comments. */
export function issueLanguageText(
  source: Pick<AiPromptSource, "title" | "body" | "comments">,
): string {
  return [source.title, source.body, ...source.comments.map((c) => c.body)].join("\n");
}
