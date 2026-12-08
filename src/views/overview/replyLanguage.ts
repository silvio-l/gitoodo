// Reading an inquiry and its reply in one's own language: which language a text is in (a small
// offline guess, no network), whether a translation into the app language helps, and where a
// translation stands while the text changes. The translation itself comes from the agent backend
// (`inquiry_translate`, cached per text hash in Rust); it is only for understanding, the original
// is what is copied and sent.

import type { Lang } from "../../i18n/define";

/** A language code without region: "de", "en", "zh", "ar" … */
export type TextLang = string;

function words(list: string): readonly string[] {
  return list.split(" ");
}

/** Short words that mark a language written in Latin letters. */
const LATIN_WORDS: Readonly<Record<string, readonly string[]>> = {
  en: words(
    "the and is to of it that you for in this with can not are have but what my be on do does would there thanks please when how why your an was will i",
  ),
  de: words(
    "der die und ist das nicht ich es zu mit ein eine auf für den dem sie wir kann auch aber wie noch bei danke bitte mein meine wird sich hallo gibt habe dass",
  ),
  es: words(
    "el la que de los las y en es un una por con para no se mi pero como gracias hola puedo está cuando también del al muy",
  ),
  fr: words(
    "le la les et est de des un une je pas que pour avec dans ce il vous merci bonjour mais sur mon ne est-ce du au peux",
  ),
  it: words(
    "il lo la che di e è un una per non con sono mi grazie ciao ma come del della anche posso questo quando",
  ),
  nl: words(
    "de het een en is van niet ik dat op te met voor je maar ook bedankt hallo kan wordt zijn mijn als",
  ),
  pt: words(
    "o a os as que de e é um uma não para com em por obrigado olá mas meu minha quando também posso isso do da",
  ),
};

const SCRIPTS: readonly (readonly [RegExp, TextLang])[] = [
  [/\p{Script=Arabic}/gu, "ar"],
  [/\p{Script=Devanagari}/gu, "hi"],
  [/[\p{Script=Hiragana}\p{Script=Katakana}]/gu, "ja"],
  [/\p{Script=Hangul}/gu, "ko"],
  [/\p{Script=Han}/gu, "zh"],
  [/\p{Script=Cyrillic}/gu, "ru"],
  [/\p{Script=Greek}/gu, "el"],
  [/\p{Script=Hebrew}/gu, "he"],
  [/\p{Script=Thai}/gu, "th"],
];

/** Fewest marker words a Latin text needs before a guess is made. */
const MIN_HITS = 2;

/** The text without what says nothing about its language: code, links, mentions, quoted lines. */
function prose(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/`[^`]*`/g, " ")
    .replace(/https?:\/\/\S+/g, " ")
    .replace(/[\w.+-]+@[\w-]+(?:\.[\w-]+)+/g, " ")
    .replace(/[@#]\S+/g, " ")
    .split("\n")
    .filter((line) => !line.trimStart().startsWith(">"))
    .join("\n");
}

/** Fewest words of one script, in lines mostly written in it, that make it the text's language. */
const MIN_SCRIPT_WORDS = 3;

/**
 * The language of a non-Latin script that whole lines of `body` are written in (at least half of
 * each such line's letters, `MIN_SCRIPT_WORDS` words in all), or `null`: a name in Cyrillic
 * beside a German label is no Russian message, a sentence in Cyrillic is.
 */
function scriptLines(body: string): TextLang | null {
  const lines = body.split("\n");
  // In the order of `SCRIPTS`: Japanese lines also hold Han, their kana decide first.
  for (const [pattern, lang] of SCRIPTS) {
    let words = 0;
    for (const line of lines) {
      const letters = (line.match(/\p{L}/gu) ?? []).length;
      const own = (line.match(pattern) ?? []).length;
      if (own === 0 || own * 2 < letters) continue;
      const spaced = line.split(/\s+/).filter((word) => word.match(pattern) !== null).length;
      // Chinese and Japanese write without spaces: two characters count as a word.
      words += Math.max(spaced, lang === "zh" || lang === "ja" ? Math.floor(own / 2) : 0);
    }
    if (words >= MIN_SCRIPT_WORDS) return lang;
  }
  return null;
}

/**
 * The language `text` is most likely in, without network: the script for non-Latin writing, else
 * the most frequent short words of a few languages. `null` when the text is too short or no
 * language stands out; then no translation is offered.
 */
export function guessLanguage(text: string): TextLang | null {
  const body = prose(text);
  const letters = (body.match(/\p{L}/gu) ?? []).length;
  if (letters < 3) return null;
  // Japanese writes Han too; its kana decide first.
  for (const [pattern, lang] of SCRIPTS) {
    const count = (body.match(pattern) ?? []).length;
    if (count / letters >= 0.3) return lang;
  }
  // A form or a mail client wraps the message in lines of its own language (labels, a footer):
  // whole lines written in another script are the message itself and decide over them.
  const lines = scriptLines(body);
  if (lines !== null) return lines;
  const words = body.toLowerCase().match(/[\p{L}'-]+/gu) ?? [];
  const scores = Object.entries(LATIN_WORDS).map(([lang, list]) => {
    const set = new Set(list);
    return [lang, words.filter((w) => set.has(w)).length] as const;
  });
  scores.sort((a, b) => b[1] - a[1]);
  const [best, second] = scores;
  if (best === undefined || best[1] < MIN_HITS) return null;
  // A clear lead, not a tie between neighbours that share words ("de", "la", "e").
  if (second !== undefined && best[1] < second[1] * 1.3 + 1) return null;
  return best[0];
}

/** Labels a contact form or a mail names the sender's language under. */
const LANGUAGE_LABEL =
  /^(?:sprache|language|lang|locale|idioma|langue|lingua|taal|língua|język|язык|мова|اللغة|语言|語言|言語|भाषा)\s*(?:[:：=]\s*|\t\s*| {2,})(.+)$/iu;
/** A language named with its code: "Russisch (ru)", "Brazilian Portuguese (pt-BR)", "ru". */
const NAMED_CODE =
  /^(?:[\p{L}-]+\s+){0,2}\(\s*([a-z]{2,3})(?:[-_][a-z0-9]{2,4})?\s*\)$|^([a-z]{2,3})(?:[-_][a-z0-9]{2,4})?$/iu;

/**
 * The language a line such as "Sprache  Russisch (ru)" or "Language: en" names, as a code; `null`
 * without such a line. A contact form knows the sender's language better than any guess.
 */
export function languageHint(text: string): TextLang | null {
  for (const raw of text.split("\n")) {
    const line = raw.replace(/[*_]/g, "").trim();
    const value = LANGUAGE_LABEL.exec(line)?.[1]?.trim();
    if (value === undefined) continue;
    const found = NAMED_CODE.exec(value);
    const code = found?.[1] ?? found?.[2];
    if (code !== undefined) return code.toLowerCase();
  }
  return null;
}

/**
 * The language of an inquiry: the one it names for its sender, else the one its message is
 * written in, before the form's or mail's own labels (`guessLanguage`).
 */
export function inquiryLanguage(text: string): TextLang | null {
  return languageHint(text) ?? guessLanguage(text);
}

/** The base code of an app language: "zh-Hans" → "zh". */
export function baseLang(lang: Lang): TextLang {
  return lang === "zh-Hans" ? "zh" : lang;
}

/** A text in `lang` needs a translation for a person reading `app`: known and different. */
export function needsTranslation(lang: TextLang | null, app: Lang): boolean {
  return lang !== null && lang !== baseLang(app);
}

/** One translation as it came back: of which text, into which language. */
export interface Translated {
  readonly source: string;
  readonly target: Lang;
  readonly text: string;
}

/**
 * Where the translation of `source` into `target` stands: none yet, being made, current, or
 * stale (the text changed since, or the app language did): then it shows with "outdated –
 * refresh" instead of being made again on every keystroke.
 */
export type TranslationState = "none" | "busy" | "fresh" | "stale" | "failed";

export function translationState(
  source: string,
  target: Lang,
  done: Translated | null,
  busy: boolean,
  failed: boolean,
): TranslationState {
  if (busy) return "busy";
  if (done !== null && done.source.trim() === source.trim() && done.target === target) {
    return "fresh";
  }
  if (failed) return "failed";
  return done === null ? "none" : "stale";
}

/** How long the text must rest before a stale translation is made again (while it is shown). */
export const TRANSLATE_DEBOUNCE_MS = 1500;
