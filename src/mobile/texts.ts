// Texts of the phone web app: only the `mobile` namespace (src/i18n/mobile.ts), in the phone's
// language, so the page does not download the whole app catalogue.

import { detectLang } from "../i18n/lang";
import type { Lang } from "../i18n/define";
import { mobile, mobileAr, mobileEs, mobileHi, mobileZhHans } from "../i18n/mobile";
import {
  mergeBlocks,
  mergeBlocksAr,
  mergeBlocksEs,
  mergeBlocksHi,
  mergeBlocksZhHans,
} from "../i18n/mergeBlocks";
import { tasks, tasksAr, tasksEs, tasksHi, tasksZhHans } from "../i18n/tasks";

type Texts = (typeof mobile)["en"];
export type TextKey = keyof Texts;

const TABLES: Readonly<Record<Lang, Texts>> = {
  de: mobile.de,
  en: mobile.en,
  "zh-Hans": mobileZhHans,
  hi: mobileHi,
  es: mobileEs,
  ar: mobileAr,
};

const LOCALES: Readonly<Record<Lang, string>> = {
  de: "de-DE",
  en: "en-GB",
  "zh-Hans": "zh-Hans-CN",
  hi: "hi-IN",
  es: "es-ES",
  ar: "ar",
};

export const lang: Lang = detectLang(
  typeof navigator === "undefined" ? [] : [...navigator.languages],
);

/** `key` in the phone's language with `{name}` variables filled in. */
export function m(key: TextKey, vars: Readonly<Record<string, string | number>> = {}): string {
  return TABLES[lang][key].replace(/\{(\w+)\}/g, (whole, name: string) => {
    const value = vars[name];
    return value === undefined ? whole : String(value);
  });
}

type TaskTexts = (typeof tasks)["en"];

const TASK_TABLES: Readonly<Record<Lang, TaskTexts>> = {
  de: tasks.de,
  en: tasks.en,
  "zh-Hans": tasksZhHans,
  hi: tasksHi,
  es: tasksEs,
  ar: tasksAr,
};

/**
 * A fixed line of the comment that finishes a task (#1876), the same words the desktop's task
 * card writes, in the phone's language.
 */
export function taskLine(
  key: "noteDone" | "noteHandBack" | "noteHandBackWith" | "remark" | "instruction",
): string {
  return TASK_TABLES[lang][key];
}

export function formatTime(date: Date): string {
  return new Intl.DateTimeFormat(LOCALES[lang], { timeStyle: "short" }).format(date);
}

export function formatDate(date: Date): string {
  return new Intl.DateTimeFormat(LOCALES[lang], { dateStyle: "medium", timeStyle: "short" }).format(
    date,
  );
}

/** A calendar day (`YYYY-MM-DD`, a release's due date) in the phone's language. */
export function formatDay(day: string): string {
  const [year, month, date] = day.split("-").map(Number);
  if (year === undefined || month === undefined || date === undefined) return day;
  const local = new Date(year, month - 1, date);
  if (Number.isNaN(local.getTime())) return day;
  return new Intl.DateTimeFormat(LOCALES[lang], { dateStyle: "medium" }).format(local);
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
/** Older waits show their date: "for 23 days" reads worse than the day itself. */
const SPAN_DAYS = 14;

/**
 * How long something has waited, short and in the phone's language ("3 Min.", "2 Std.",
 * "5 days"), or `null` from two weeks on or for a date in the future (a clock off by more).
 */
export function formatSpan(since: Date, now: Date): string | null {
  const elapsed = now.getTime() - since.getTime();
  if (!Number.isFinite(elapsed) || elapsed < -MINUTE || elapsed >= SPAN_DAYS * DAY) return null;
  const [value, unit] =
    elapsed < HOUR
      ? [Math.max(1, Math.floor(elapsed / MINUTE)), "minute"]
      : elapsed < DAY
        ? [Math.floor(elapsed / HOUR), "hour"]
        : [Math.floor(elapsed / DAY), "day"];
  return new Intl.NumberFormat(LOCALES[lang], {
    style: "unit",
    unit,
    unitDisplay: unit === "day" ? "long" : "short",
  }).format(value);
}

type MergeBlockTexts = (typeof mergeBlocks)["en"];
export type MergeBlockTextKey = keyof MergeBlockTexts;

const MERGE_BLOCK_TABLES: Readonly<Record<Lang, MergeBlockTexts>> = {
  de: mergeBlocks.de,
  en: mergeBlocks.en,
  "zh-Hans": mergeBlocksZhHans,
  hi: mergeBlocksHi,
  es: mergeBlocksEs,
  ar: mergeBlocksAr,
};

/**
 * A text of the desktop's card of a merge held back (#3032, `mergeBlocks.*`), in the phone's
 * language with `{name}` variables filled in: the phone says it in the same words.
 */
export function mergeText(
  key: MergeBlockTextKey,
  vars: Readonly<Record<string, string | number>> = {},
): string {
  return MERGE_BLOCK_TABLES[lang][key].replace(/\{(\w+)\}/g, (whole, name: string) => {
    const value = vars[name];
    return value === undefined ? whole : String(value);
  });
}
