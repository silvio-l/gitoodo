// Text catalogue: one file per namespace with German and English (./catalogue), the other
// languages in ./locales with the same keys (checked by the compiler and by i18n.test.ts).
// Keys are addressed as "<namespace>.<key>". Language follows the setting (mirrored in
// localStorage) or the system (navigator.languages); regional variants map to their language,
// everything unsupported falls back to English. `setLanguage` switches at runtime; the app
// re-renders through `useLanguage`. Plurals, numbers and dates go through Intl.

import { useSyncExternalStore } from "react";

import { catalogue, type Catalogue, type Translation } from "./catalogue";
import { LANGS, type Lang, type Plural } from "./define";
import { detectLang } from "./lang";
import { ar } from "./locales/ar";
import { es } from "./locales/es";
import { hi } from "./locales/hi";
import { zhHans } from "./locales/zh-Hans";

export { LANGS, type Lang } from "./define";
export { detectLang, matchLang } from "./lang";

type Namespace = keyof Catalogue;
type Source<N extends Namespace> = Catalogue[N]["de"];

/** Keys of plain texts, for `t`. */
export type MessageKey = {
  [N in Namespace]: {
    [K in keyof Source<N> & string]: Source<N>[K] extends string ? `${N}.${K}` : never;
  }[keyof Source<N> & string];
}[Namespace];

/** Keys of plural texts, for `tp`. */
export type PluralKey = {
  [N in Namespace]: {
    [K in keyof Source<N> & string]: Source<N>[K] extends string ? never : `${N}.${K}`;
  }[keyof Source<N> & string];
}[Namespace];

type Vars = Readonly<Record<string, string | number>>;

function source(language: "de" | "en"): Translation {
  const namespaces = Object.keys(catalogue) as Namespace[];
  return Object.fromEntries(
    namespaces.map((ns) => [ns, catalogue[ns][language]]),
  ) as unknown as Translation;
}

/** All languages, complete. Exported for the parity guard and the landing page's support texts. */
export const tables: Readonly<Record<Lang, Translation>> = {
  de: source("de"),
  en: source("en"),
  "zh-Hans": zhHans,
  hi,
  es,
  ar,
};

/** BCP 47 locale for Intl per language (English: day-month-year, 24-hour time). */
export const LOCALES: Readonly<Record<Lang, string>> = {
  de: "de-DE",
  en: "en-GB",
  "zh-Hans": "zh-Hans-CN",
  hi: "hi-IN",
  es: "es-ES",
  ar: "ar",
};

/** Own name of each language, shown in the picker regardless of the current language. */
export const ENDONYMS: Readonly<Record<Lang, string>> = {
  de: "Deutsch",
  en: "English",
  "zh-Hans": "中文（简体）",
  hi: "हिन्दी",
  es: "Español",
  ar: "العربية",
};

function isLang(value: unknown): value is Lang {
  return typeof value === "string" && (LANGS as readonly string[]).includes(value);
}

/**
 * The system's languages as the shell reports them (#1121). The shell starts with the chosen
 * language, so the webview's `navigator.languages` names that one instead of the system's until
 * the next start; `null` until known, then `navigator.languages` counts.
 */
let systemLanguages: readonly string[] | null = null;

function systemLang(): Lang {
  if (systemLanguages !== null) return detectLang(systemLanguages);
  return detectLang(
    typeof navigator === "undefined" ? [] : [...navigator.languages, navigator.language],
  );
}

/** Mirror of the language setting: settings.json arrives async, the texts are needed at load. */
const LANGUAGE_KEY = "gitoodo.language";

function chosenLang(): Lang | null {
  try {
    const value = localStorage.getItem(LANGUAGE_KEY);
    return isLang(value) ? value : null;
  } catch {
    return null;
  }
}

/** Shown language; a live binding, so importers always read the current value. */
export let lang: Lang = chosenLang() ?? systemLang();

/** The choice last applied; "system" also before the settings arrive without a stored mirror. */
let current: Lang | "system" = chosenLang() ?? "system";

/** Writing direction of a language. */
function direction(language: Lang): "rtl" | "ltr" {
  return language === "ar" ? "rtl" : "ltr";
}

/** Locale string for Intl APIs in the current language. */
function locale(): string {
  return LOCALES[lang];
}

interface Formats {
  readonly relative: Intl.RelativeTimeFormat;
  readonly number: Intl.NumberFormat;
  readonly plural: Intl.PluralRules;
  readonly dateTime: Intl.DateTimeFormat;
}

function formatsFor(language: Lang): Formats {
  const tag = LOCALES[language];
  return {
    relative: new Intl.RelativeTimeFormat(tag, { numeric: "always", style: "short" }),
    // No grouping: the numbers are counts and issue numbers ("#1234", never "#1.234").
    number: new Intl.NumberFormat(tag, { useGrouping: false }),
    plural: new Intl.PluralRules(tag),
    dateTime: new Intl.DateTimeFormat(tag, { dateStyle: "medium", timeStyle: "medium" }),
  };
}

let formats = formatsFor(lang);

function applyToDocument(language: Lang): void {
  if (typeof document === "undefined") return;
  document.documentElement.lang = language;
  document.documentElement.dir = direction(language);
}

applyToDocument(lang);

const listeners = new Set<() => void>();

/**
 * Applies the language setting right away and remembers it for the next load (the texts are
 * needed before settings.json arrives). Subscribers of `useLanguage` re-render on a change.
 */
export function setLanguage(choice: Lang | "system"): void {
  current = choice;
  try {
    if (choice === "system") localStorage.removeItem(LANGUAGE_KEY);
    else localStorage.setItem(LANGUAGE_KEY, choice);
  } catch {
    // Without storage the choice still applies until the window closes.
  }
  show(choice === "system" ? systemLang() : choice);
}

/**
 * Takes the system's languages from the shell (#1121); an empty list keeps `navigator.languages`.
 * With "System" chosen the shown language follows them right away.
 */
export function setSystemLanguages(languages: readonly string[]): void {
  systemLanguages = languages.length > 0 ? [...languages] : null;
  if (current === "system") show(systemLang());
}

function show(next: Lang): void {
  if (next === lang) return;
  lang = next;
  formats = formatsFor(next);
  applyToDocument(next);
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Current language; the calling component re-renders when it changes. The same on a static
 * render (the tests' `renderToStaticMarkup`), which asks for the server snapshot.
 */
export function useLanguage(): Lang {
  const now = () => lang;
  return useSyncExternalStore(subscribe, now, now);
}

function lookup(language: Lang, key: string): unknown {
  const dot = key.indexOf(".");
  const table = tables[language][key.slice(0, dot) as Namespace] as Readonly<
    Record<string, unknown>
  >;
  return table[key.slice(dot + 1)];
}

/** First strong isolate and pop directional isolate (Unicode bidi, UAX #9). */
const FSI = "\u2068";
const PDI = "\u2069";

/**
 * Puts the placeholders into the text. With `isolate` (right-to-left UI texts, #1056) every text
 * value is a bidi isolate that takes its direction from its own first strong letter, together with
 * an `@` or `#` written right before the placeholder: "owner/repo #15", "~/gitoodo/repos" and
 * "@alex" keep their order inside Arabic text, Arabic values stay right to left. Numbers are
 * formatted in the language's digits and need no isolate. Texts for the forge (`tFor`) stay
 * plain, so mentions and the question format are read as written.
 */
function fill(text: string, vars: Vars | undefined, isolate = false): string {
  if (vars === undefined) return text;
  return text.replace(/([@#]?)\{(\w+)\}/g, (whole, mark: string, name: string) => {
    const value = vars[name];
    if (value === undefined) return whole;
    if (typeof value === "number") return mark + formatNumber(value);
    return isolate && value !== "" ? `${FSI}${mark}${value}${PDI}` : mark + value;
  });
}

/** Whether UI texts isolate their values: in right-to-left languages. */
function isolating(): boolean {
  return direction(lang) === "rtl";
}

/** Number in the digits and grouping of the current language. */
function formatNumber(value: number): string {
  return formats.number.format(value);
}

/** A count on its own, e.g. a key number on the overview, in the digits of the language. */
export function formatCount(value: number): string {
  return formatNumber(value);
}

/**
 * A language's name in the current language, e.g. "en" → "Englisch" (#2368); the code itself
 * where the system has no name for it.
 */
export function formatLanguageName(code: string): string {
  try {
    return new Intl.DisplayNames(locale(), { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}

/** Names joined as a list in the current language, e.g. "A, B und C". */
export function formatList(items: readonly string[]): string {
  return new Intl.ListFormat(locale(), { type: "conjunction" }).format(items);
}

/** Weekday and calendar date in the current language, e.g. "Fri, 20 Nov 2026". */
export function formatWeekdayDate(date: Date): string {
  return date.toLocaleDateString(locale(), {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
  });
}

/** Name of a weekday (1 = Monday … 7 = Sunday) in the current language, e.g. "Montag". */
export function formatWeekdayName(day: number): string {
  // 16 Nov 2026 is a Monday.
  return new Date(2026, 10, 15 + day).toLocaleDateString(locale(), { weekday: "long" });
}

/** Short weekday, day, month and clock time in the current language, e.g. "So., 22. Nov., 10:00". */
export function formatWeekdayDayTime(epochMs: number): string {
  return new Date(epochMs).toLocaleString(locale(), {
    weekday: "short",
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** Short month name in the current language, e.g. "Nov". */
export function formatMonth(date: Date): string {
  return date.toLocaleDateString(locale(), { month: "short" });
}

export function t(key: MessageKey, vars?: Vars): string {
  const text = lookup(lang, key);
  return fill(typeof text === "string" ? text : key, vars, isolating());
}

/**
 * Runs `render` with the texts, numbers and dates of `language` and returns to the shown language
 * afterwards; nothing re-renders. For words the window prepares for another device, e.g. the
 * status page for a paired phone in the phone's language (#2115). `render` must be synchronous.
 */
export function inLanguage<T>(language: Lang, render: () => T): T {
  const shown = lang;
  const shownFormats = formats;
  lang = language;
  formats = formatsFor(language);
  try {
    return render();
  } finally {
    lang = shown;
    formats = shownFormats;
  }
}

/** Text of `key` in a fixed language, e.g. English search terms that work in every locale. */
export function tIn(language: Lang, key: MessageKey): string {
  const text = lookup(language, key);
  return typeof text === "string" ? text : key;
}

/** Text of `key` in a fixed language with its variables, e.g. a line posted on the forge (#980). */
export function tFor(language: Lang, key: MessageKey, vars?: Vars): string {
  return fill(tIn(language, key), vars);
}

/** Plural category for `count` in `language`, falling back to `other` when the text lacks it. */
export function pluralForm(language: Lang, plural: Plural, count: number): string {
  const category = new Intl.PluralRules(LOCALES[language]).select(count);
  return plural[category] ?? plural.other;
}

/** Plural text: picks the form for `count` and fills `{count}` and the other variables. */
export function tp(key: PluralKey, count: number, vars?: Vars): string {
  const plural = lookup(lang, key) as Plural | undefined;
  if (plural === undefined) return key;
  const category = formats.plural.select(count);
  return fill(plural[category] ?? plural.other, { ...vars, count }, isolating());
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** "vor 12 Min." / "12 min ago"; under a minute "gerade eben" / "just now". */
export function formatAge(ms: number): string {
  if (ms < MINUTE) return t("shell.justNow");
  if (ms < HOUR) return formats.relative.format(-Math.floor(ms / MINUTE), "minute");
  if (ms < DAY) return formats.relative.format(-Math.floor(ms / HOUR), "hour");
  return formats.relative.format(-Math.floor(ms / DAY), "day");
}

/**
 * A short running time for tight rows (#723): "jetzt" / "now" under a minute, then "12 Min." /
 * "12m", "6 Std." / "6h", "3 T." / "3d" in the narrow unit style of the current language.
 */
export function formatElapsed(ms: number): string {
  if (ms < MINUTE) return t("overview.workNow");
  const [value, unit] =
    ms < HOUR
      ? [Math.floor(ms / MINUTE), "minute"]
      : ms < DAY
        ? [Math.floor(ms / HOUR), "hour"]
        : [Math.floor(ms / DAY), "day"];
  return new Intl.NumberFormat(locale(), {
    style: "unit",
    unit,
    unitDisplay: "narrow",
    useGrouping: false,
  }).format(value);
}

/** Exact local date and time in the current language, e.g. for a hover title. */
export function formatDateTime(epochMs: number): string {
  return formats.dateTime.format(epochMs);
}

/**
 * A coming point in time, short: "14:30" today, "Mon 09:00" within six days, else with the date
 * ("3 Mar, 09:00"). For reset times in the status bar.
 */
export function formatSoon(epochMs: number, now: number): string {
  const at = new Date(epochMs);
  const today = new Date(now);
  const sameDay = at.toDateString() === today.toDateString();
  const options: Intl.DateTimeFormatOptions = { hour: "2-digit", minute: "2-digit" };
  if (!sameDay) {
    if (epochMs - now < 6 * DAY) options.weekday = "short";
    else Object.assign(options, { day: "numeric", month: "short" });
  }
  return at.toLocaleString(locale(), options);
}

/** A clock time in the current language, e.g. "01:00" (de) or "01:00 AM" (en). */
export function formatClock(epochMs: number): string {
  return new Date(epochMs).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
}

/**
 * When data from earlier was read (#1694), short: the clock time today ("14:32"), else with the
 * day ("23 Nov, 14:32"), and in another year with the year too.
 */
export function formatEarlier(epochMs: number, now: number): string {
  const at = new Date(epochMs);
  const today = new Date(now);
  if (at.toDateString() === today.toDateString()) return formatClock(epochMs);
  const options: Intl.DateTimeFormatOptions = {
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  };
  if (at.getFullYear() !== today.getFullYear()) options.year = "numeric";
  return at.toLocaleString(locale(), options);
}

/** Whole percent in the current language, e.g. "42 %" (de) or "42%" (en). */
export function formatPercent(percent: number): string {
  return (percent / 100).toLocaleString(locale(), { style: "percent", maximumFractionDigits: 0 });
}

/**
 * A percent with up to two decimals (one from 10 %), e.g. "1,41 %" (de) or "0.35%" (en): a pace
 * per hour, too small for whole percent, exact enough to check a projection by hand (#1874).
 */
export function formatPercentFine(percent: number): string {
  return (percent / 100).toLocaleString(locale(), {
    style: "percent",
    maximumFractionDigits: Math.abs(percent) < 10 ? 2 : 1,
  });
}

/**
 * An amount in US dollars in the current language (#1713), e.g. "12,40 $" (de) or "$12.40" (en):
 * cents below 100 dollars, whole dollars above.
 */
export function formatUsd(usd: number): string {
  return usd.toLocaleString(locale(), {
    style: "currency",
    currency: "USD",
    currencyDisplay: "narrowSymbol",
    maximumFractionDigits: usd >= 100 ? 0 : 2,
    minimumFractionDigits: usd >= 100 ? 0 : 2,
  });
}

/** Calendar date in the current language, e.g. "3 Mar 2027". */
export function formatDate(date: Date): string {
  return date.toLocaleDateString(locale(), { day: "numeric", month: "short", year: "numeric" });
}

/** Short day and month in the current language, e.g. "9 Nov" or "9. Nov.". */
export function formatDayMonth(date: Date): string {
  return date.toLocaleDateString(locale(), { day: "numeric", month: "short" });
}

/**
 * A short running time with seconds (#1421) in the narrow units of the current language, e.g.
 * "42s" below a minute, then "2m 5s".
 */
export function formatSeconds(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const unit = (value: number, name: "second" | "minute") =>
    value.toLocaleString(locale(), { style: "unit", unit: name, unitDisplay: "narrow" });
  if (seconds < 60) return unit(seconds, "second");
  return `${unit(Math.floor(seconds / 60), "minute")} ${unit(seconds % 60, "second")}`;
}

/**
 * Time left as days and hours (#1846), e.g. "5 T 22 Std." / "5d 22h"; below a day hours and
 * minutes, below an hour minutes (at least one). Rounded down, so it never promises more time
 * than there is. The units come from the catalogue, so every engine writes them alike.
 */
export function formatDuration(ms: number): string {
  const minutes = Math.max(1, Math.floor(ms / MINUTE));
  const days = Math.floor(minutes / (24 * 60));
  const hours = Math.floor(minutes / 60) % 24;
  const rest = minutes % 60;
  if (days > 0) {
    return hours > 0
      ? t("kpi.durationDaysHours", { days, hours })
      : t("kpi.durationDays", { days });
  }
  if (hours > 0) {
    return rest > 0
      ? t("kpi.durationHoursMinutes", { hours, minutes: rest })
      : t("kpi.durationHours", { hours });
  }
  return t("kpi.durationMinutes", { minutes: rest });
}

/** A span of time as hours below a day, else days with one decimal below ten, e.g. "3.5 days". */
export function formatSpan(seconds: number): string {
  const hours = seconds / 3600;
  // Below an hour in whole minutes (at least one), so a quick answer never reads "0 hours".
  const [value, unit] =
    hours < 1
      ? [Math.max(1, Math.round(seconds / 60)), "minute"]
      : hours < 24
        ? [hours, "hour"]
        : [hours / 24, "day"];
  return value.toLocaleString(locale(), {
    style: "unit",
    unit,
    unitDisplay: "long",
    maximumFractionDigits: value < 10 ? 1 : 0,
  });
}

/** A size on disk in the current language, e.g. "1,2 GB" or "350 MB" (decimal units, like Finder). */
export function formatBytes(bytes: number): string {
  const units = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte"] as const;
  let value = Math.max(0, bytes);
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return value.toLocaleString(locale(), {
    style: "unit",
    unit: units[unit],
    unitDisplay: "short",
    maximumFractionDigits: value < 10 && unit > 1 ? 1 : 0,
  });
}

/**
 * Bytes in binary units (KiB, MiB, GiB), for limits the code sets in powers of two: 16 MiB
 * stays "16 MiB" and never turns into "17 MB" ([`formatBytes`] counts in thousands). The IEC
 * symbols are the same in every language; in right-to-left languages number and symbol are
 * isolated left to right.
 */
export function formatBinaryBytes(bytes: number): string {
  const units = ["KiB", "MiB", "GiB", "TiB"] as const;
  let value = Math.max(0, bytes);
  if (value < 1024) return formatBytes(value);
  let unit = -1;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const number = value.toLocaleString(locale(), { maximumFractionDigits: value < 10 ? 1 : 0 });
  const text = `${number}\u00a0${units[unit] ?? "TiB"}`;
  return isolating() ? `\u2066${text}\u2069` : text;
}

/** Digits 0-9 of the current language, for numbers the Rust side fills in. */
export function digits(): string {
  return Array.from({ length: 10 }, (_, d) => formats.number.format(d)).join("");
}
