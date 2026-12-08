// Language names and word lists for detecting the requested answer language (#155).
// The AI instructions themselves live in core/builtinPrompts and are always English.

import type { Lang } from "./index";

/** English names used inside AI instructions; UI endonyms are only used for matching input. */
export const ANSWER_LANGUAGE_NAMES: Readonly<Record<Lang, string>> = {
  de: "German",
  en: "English",
  es: "Spanish",
  "zh-Hans": "Simplified Chinese",
  hi: "Hindi",
  ar: "Arabic",
};

/** Free language names (lower case) that map to an app language. */
export const LANGUAGE_NAMES: Readonly<Record<string, Lang>> = {
  german: "de",
  deutsch: "de",
  english: "en",
  englisch: "en",
  spanish: "es",
  spanisch: "es",
  español: "es",
  espanol: "es",
  chinese: "zh-Hans",
  chinesisch: "zh-Hans",
  中文: "zh-Hans",
  简体中文: "zh-Hans",
  hindi: "hi",
  हिन्दी: "hi",
  हिंदी: "hi",
  arabic: "ar",
  arabisch: "ar",
  العربية: "ar",
};

/** Frequent short words per language for the issue-language guess. */
export const STOPWORDS: Readonly<Record<"de" | "en" | "es", readonly string[]>> = {
  de: [
    "der",
    "die",
    "das",
    "und",
    "ist",
    "nicht",
    "ich",
    "wir",
    "mit",
    "für",
    "auf",
    "ein",
    "eine",
    "soll",
    "oder",
    "wird",
    "auch",
  ],
  en: [
    "the",
    "and",
    "is",
    "not",
    "with",
    "for",
    "this",
    "that",
    "should",
    "we",
    "you",
    "it",
    "of",
    "to",
    "be",
    "are",
    "or",
  ],
  es: [
    "el",
    "la",
    "los",
    "las",
    "y",
    "es",
    "no",
    "con",
    "para",
    "que",
    "una",
    "del",
    "por",
    "se",
    "debe",
    "como",
    "o",
  ],
};
