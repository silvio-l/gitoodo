// Decisions of the landing page that do not touch the DOM: which installer to offer for which
// system, and which language a visitor gets. Shared by the build (render.ts) and the browser
// (client.ts), and covered by logic.test.ts.

import { detectLang } from "../../src/i18n/lang";
import type { Lang } from "../../src/i18n/define";

export const SITE_LANGS = [
  "de",
  "en",
  "zh-Hans",
  "hi",
  "es",
  "ar",
] as const satisfies readonly Lang[];

/** Key under which the client remembers an explicit language choice. */
export const LANGUAGE_KEY = "gitoodo.site.language";

/** Key under which the client remembers an explicit theme ("light" or "dark"; none = system). */
export const THEME_KEY = "gitoodo-theme";

export type Os = "mac" | "windows" | "other";

/** What User-Agent Client Hints say without asking (navigator.userAgentData), where available. */
export interface ClientHints {
  /** "macOS", "Windows", "Linux", "Android", … */
  readonly platform?: string;
  readonly mobile?: boolean;
}

/**
 * Desktop system of the visitor; phones and tablets are "other" (no desktop installer). Client
 * Hints (Chromium browsers) win over the user agent string, which they may freeze; Safari and
 * Firefox only have the string.
 */
export function detectOs(userAgent: string, maxTouchPoints = 0, hints?: ClientHints): Os {
  const platform = hints?.platform?.toLowerCase() ?? "";
  if (hints?.mobile === true) return "other";
  if (platform === "macos") return maxTouchPoints > 1 ? "other" : "mac";
  if (platform === "windows") return "windows";
  if (platform !== "") return "other";
  const ua = userAgent.toLowerCase();
  if (/android|iphone|ipad|ipod|mobile/.test(ua)) return "other";
  // iPadOS reports itself as a Mac; touch points give it away.
  if (ua.includes("macintosh") || ua.includes("mac os x")) {
    return maxTouchPoints > 1 ? "other" : "mac";
  }
  if (ua.includes("windows")) return "windows";
  return "other";
}

/**
 * Language for a visit to the root page: only an explicit earlier choice redirects (a stored "en"
 * or an unknown value stays); the browser languages never do, they only offer a hint
 * (`suggestLang`). null means "stay on the root (English) page".
 */
export function redirectLang(stored: string | null): Lang | null {
  const chosen = SITE_LANGS.find((l) => l === stored);
  return chosen === undefined || chosen === "en" ? null : chosen;
}

/**
 * Language the English root page offers in a one-time hint: the first supported browser language,
 * unless it is English or the visitor has chosen a language before. Dismissing the hint stores
 * "en" under LANGUAGE_KEY, which ends the hint as an explicit choice.
 */
export function suggestLang(stored: string | null, languages: readonly string[]): Lang | null {
  if (stored !== null) return null;
  const detected = detectLang(languages);
  return detected === "en" ? null : detected;
}

/**
 * The tab a key press in a tablist moves to: arrow keys (mirrored in RTL, wrapping at both ends),
 * Home and End. null for every other key.
 */
export function tabTarget(key: string, index: number, count: number, rtl: boolean): number | null {
  const next = rtl ? "ArrowLeft" : "ArrowRight";
  const prev = rtl ? "ArrowRight" : "ArrowLeft";
  if (key === next) return (index + 1) % count;
  if (key === prev) return (index - 1 + count) % count;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return null;
}
